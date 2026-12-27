---
title: Read Notices as a briefing, then let it go
description: Read notifications twice a day as one line per source, hand what needs you to Todos, and let go of the whole digest in one key.
---

Notices gathers notifications from services and apps into a digest at
fixed times, 08:00 and 16:30 by default. You read one line per source,
see what changed, and let go of the whole digest in one key. Press `t` on a line that needs action, such as a failed payment, to add it
to Todos. Qualifying verified alerts create automatically, with the authenticated
domain in the title and reason. Other alerts explain why they stayed suggestions.

```bash
mxr notices                  # the latest digest and what arrived since
mxr notices let-go --dry-run # what letting go would do
mxr notices let-go           # let go of exactly that set
```

In the web app press `g u`, or open the Notices card on Now. In the TUI,
pick **Notices** in the sidebar.

Press `Space` to peek at a line, or `o` to open its email. Either marks that
line seen: bold and bright becomes normal-weight grey, without letting go
of the update. A tracker line without an email, such as a parcel, cannot
open an email with `o`; use `Space` to peek at it. Selecting a line alone
does not mark it seen. This is local
mxr state, shared by its clients and independent of the email's read flag.
New folded mail, a changed fact or a tracker transition makes the line
unseen again.
New content arriving while a peek or email remains open stays unseen.
Close and reopen it to acknowledge that new revision. A background refresh
alone never acknowledges it.

To acknowledge a line from a script, copy its `id`, `account_id` and
`seen_revision` from `mxr notices --format json`:

```bash
mxr modes seen notices ROW_ID --account ACCOUNT_ID --revision SEEN_REVISION --dry-run --format json
mxr modes seen notices ROW_ID --account ACCOUNT_ID --revision SEEN_REVISION --format json
```

An acknowledgment of an older revision never calms newer content. Keep the
revision you inspected rather than substituting one from a later fetch.
[MCP clients](/reference/mcp/#acknowledge-an-inspected-row) use
`mxr_mode_row_seen`; it previews unless `confirm` is true.

Delivery updates and calendar invites have a Notices home too. Their existing
specialist views remain available. `mxr why MESSAGE_ID --format json` names the
stored deciding claim; Inbox chips and arrivals use the same answer. A done
mark, snooze or expired item still controls whether it is open in Notices.
The stored-assessment details require changes made after
`v0.6.158`; that release does not include them.

## Verified alerts create a to-do once

A new sign-in, failed payment or linked delivery problem can create a task
when mxr independently verifies Google's receiver seal, aligned sender and
handling age from the original message. It needs three different earlier
verified messages from that domain in this account over at least 30 days.
The candidate must be unread in Inbox, handled within 24 hours and fetched
live after initial sync. Archived, history, refetched and known imported
mail do not qualify. Gmail-compatible extensions on another server do not
make that server trusted; Outlook and generic IMAP explain the missing evidence.

The title names the domain, such as `Check new sign-in · accounts.google.com`.
There is at most one alert group per domain and alert kind each local day.
Independent requests in that email, such as updating details for a different
account, keep separate tasks under the same verified claim. Copying or
resealing the original cannot create that group again on a later day. Existing
undo and task controls remain available. No email can trigger a payment,
external action or automatic task closing.

A verified domain and receiver handling age do not prove the alert's truth
or a new SMTP delivery. A fresh intact imported/replayed copy can qualify
when the provider cannot distinguish it, and a domain with established
history may send misleading text. Read the named domain and source before
acting. Unsupported signatures, absent evidence and stale mail stay suggestions.

Automatic alert creation defaults on. To switch it off:

```toml
[notices]
auto_todo_alerts = false
```

`mxr notices alert-audit --format json` prints local counts from stored evidence.
It opens read-only, starts no daemon, sends nothing and emits no mail content.
It cannot grade false positives without your labels or recover missing evidence.

## Each source is one line, sorted by what it asks of you

Notices starts with automated inbox mail and retains eligible mail whose
inbox removal mxr observed through sync. These are the same senders the
classifier puts in Notices, such as `notifications@github.com` or a
`no-reply` address. Thirty emails from twelve senders read as twelve
lines, in three sections that never change order. If sync observes an archive
in Gmail or another client, the update stays here with a labelled
"left the inbox · observed" date, showing when mxr observed the change (the archive
may have happened earlier). This is a server location, not a completion signal;
let go in Notices when you are finished. The line's filing marker follows its newest
email, so an older archived message never labels newer inbox mail as filed.
Parcel tracker rows describe the delivery, not one email, and have no such date.
The marker clears if that newest email returns to the inbox. Existing expiry,
source settings and let-go decisions still apply; this does not pull in mail
first discovered already archived.

Inspect the eligible digest and post-cut lines without acknowledging them:

```bash
mxr notices --format json \
  | jq '[.needs_a_look[], .changed[], .routine[], .since.lines[]]
        | map(select(.source_filed_at != null)
              | {id, source_name, latest_message_id, source_filed_at})'
```

An empty array means no returned line has current filing evidence. It does
not prove that every source email is still in the inbox. See the
[field contract](/reference/json-output/#source-filing-evidence).

The sections are:

| Section | What lands there |
|---|---|
| **Needs a look** | A new sign-in, a failed payment, a failing build, a parcel with a delivery problem, or words like "failed", "declined" or "suspended" in the subject. One line per kind of message: two failed-payment emails from one source ("Payment failed" and "Payment failed again") are one line that shows the latest and counts both. |
| **Changed** | A source that is new, a kind of message it hasn't sent before, a number that moved, a build that went green again, an incident that was resolved, a parcel that moved. |
| **Routine** | Everything else, one line per source with a count. In the web app, Routine is one line, "Routine · 16 sources", with a chevron, until you press `Enter` or click it to open it. |

Each line is a fact, not the subject as written. The rules clean the
subject (they drop "Re:", "[acme/api]" tags and the sender's brand), and
when the subject says nothing ("Your weekly update is here") they use the
first line of the body that does. The rules write the line.

### A model can say what the email says

When the fact is only the subject, "Your receipt from Perplexity", and you
have a model configured for summaries (`[llm]`, the same one that writes
the gist in the reader), the line swaps to a one-line gist once it is ready:
"Receipt: $24.00 for Perplexity Pro, renews 14 Nov". The subject moves to
the line's hover text and the top of its details. Until the gist arrives,
with no model, or when it fails, the line shows the rules' fact exactly as
before. There is no spinner.

A gist is only kept when every number in it appears in the email, in any
spelling ("24" for "24.00", "1.234,50" for "1,234.50"). A gist with an
amount, date, count or ID the email does not contain is dropped, and so is
one with a currency the email never names. The email's text goes to the
model under the same privacy rule as `mxr summarize`; a cloud model sees it
only if that is what you configured for summaries.

```bash
mxr briefing gists THREAD_ID --generate --automated --format json
```

`--automated` also queues receipts, alerts and other automated mail, which
`--generate` alone leaves out.

Numbers are quoted from the email. When the previous email of the same
kind quoted a number with the same unit, the line adds the change,
computed by code: "21.3 km over 3 runs, up 12% on last week". Two
different units, such as miles and kilometres or pounds and dollars, get
no change at all rather than a guess.

Builds and incidents fold into one line with their current state:
"Run failed: CI - main" for the latest of three failing runs, with how
long it has been failing. Parcels from [Deliveries](/guides/deliveries/)
show where the parcel is on its way under the fact, such as "Shipped ·
next: out for delivery". Their available item names, tracking or order
references, and delivery estimates sit in the details.

In the web app, the page says its count once ("31 notices from 12 sources")
and names the cut in its header ("16:30 digest"). A line is the source and
its fact on one row. The lit line shows its keys, `Space` peek, `e` let go,
`t` to-do and `o` email, with a **⋯** menu for the rest, and the same keys
show in the status bar. Press `Space` on a line to open its details under it:
the first few lines of the latest email, why the update is here, the numbers
the mail quoted, a parcel's items and references, and the link and the
email. When a gist replaced the subject, the details also show the subject,
what the email asks of you if it does, and which model wrote the line. The
email's lines load when the details open, as plain text. `Escape` closes
them. The TUI's `Space` opens the same details under the line, without the
gist lines.

## The digest is a fixed cut; mail after it waits

The digest holds everything that arrived by the latest cut and that you
haven't let go of. Anything left from an earlier digest folds into this
one instead of stacking. Active importance breakthroughs bypass the cut and
surface straight in **Needs a look** as soon as they arrive. Other mail that
arrives after the cut sits below the digest as "arriving for 16:30" until the next cut. When that cut is on another day, the
label names it: "arriving for 08:00 tomorrow". You can expand and open those
post-cut items early in the web app, iPhone app and Raycast.

```bash
mxr notices --cut 08:00                    # the 08:00 cut, today or yesterday
mxr notices --cut 2026-10-07T08:00:00Z     # or RFC3339
```

To change the times, set `notices.cuts` in your config to one to four
times. See the [config reference](/reference/config/#notices).

```toml
[notices]
cuts = ["07:30", "12:00", "18:00"]
```

## Let go of the digest in one key

Letting go takes every notice in the cut out of Notices. Shown or hidden,
the whole cut goes, and nothing that arrived after it. The page counts the
notices it shows, and says under them how many more are hidden and why:
from sources you muted, with no change, or out of date. A conversation no
other mode holds is archived at your provider, the same rule as
[done here](/guides/now/#act-on-a-row-in-its-own-mode); one that Todos
still holds stays in the inbox.

Preview first:

```bash
mxr notices let-go --dry-run
```

The preview gives the same count as the page. Then it names the exceptions:
how many more it clears that the page does not show, and how many are in
Todos too and stay there. Without `--dry-run`, `mxr notices let-go` previews and
then lets go of exactly the set it previewed, and prints an id for
`mxr undo`. If mail landed in the cut between the two, it refuses and asks
you to preview again.

To let go of one source only:

```bash
mxr notices let-go --source github.com/acme/api --dry-run
```

The keys:

| Key | What it does |
|---|---|
| `Enter` | Open Routine, when it is collapsed (web) |
| `Space` | Open or close the details under this line |
| `E` | Let go of the digest, after a preview |
| `e` | Let go of the emails in this row, after a preview when it holds more than 20. Other rows from the same source stay |
| `t` | This needs me: make a to-do from the line |
| `P` | Tune this source |
| `L` | Open the line's link (a tracker page, a build). Never a pay link |
| `y` | Copy the line's one-time code |
| `o` | Open the email itself |
| `s` | Pin or unpin the latest email behind this line |
| `u` | Undo |
| `?` | What Notices is for, then its keys |

## Pin an email before sweeping its sender

In Notices, `s` pins the selected line's latest email. The pin is local and
survives reloads; changes made in the CLI, terminal or web app appear when
the digest refreshes. It protects that email from a sweep, rather than
pinning every future email from the sender.

To sweep the sender, choose **Sweep this sender out of Notices** in the
palette (**Sweep this sender out of Notices**). It previews first,
applies to that line's account,
leaves pinned emails in place and asks before archiving. Cancel to leave
the mail untouched, or use `u` after applying to undo it. Parcel trackers
do not offer a sender sweep.

In the TUI, the `Account:` line shows the configured name and address when
they fit; otherwise, it favors the address.

## Alert suggestions explain why no automatic to-do was created

A new sign-in, failed payment or delivery problem leads Needs a look.
Press `t` or use the button to add it to Todos. The suggestion shows the
sender's domain beside its display name and explains why automatic
creation was held.

Gmail reports that it does not give mxr an attested receiving verdict for
the message. Outlook and generic IMAP report that the server does not give
mxr a verified sender. A header that merely says `mx.google.com` is not
sufficient proof; imported mail can contain supplied headers and dates.
No current live adapter enables automatic alert creation. Other to-do
detection continues as before.

The automatic-alert decision requires genuine receiver evidence,
independent earlier mail from the exact domain and a fresh unread inbox
arrival outside backfill. Its title names the authenticated domain; its
claim permits one task per account, domain, alert kind and local day.
`[notices] auto_todo_alerts` defaults on; `false` disables this path without
changing manual `t`.

```sh
mxr notices --format json
mxr notices alert-audit --format json
```

Alert lines carry `auto_todo` with `state`, `reason_code` and `reason_text`.
The audit reads stored provenance and current eligibility locally,
without starting a daemon, writing data or printing message content.
Its counts do not measure semantic accuracy: `precision_evaluated` stays
false. Run it after the daemon has upgraded the database schema.

Authentication proves sender identity, not alert truth. A domain with
enough prior history or a service that includes user-controlled text
could satisfy the heuristic. Any automatically created title must name
the actual authenticated domain.

`t` on any other line makes a to-do from it too.

## One-time codes and alerts expire and never show

Some updates stop mattering:

| Kind | Stops showing |
|---|---|
| One-time code | After the lifetime it states, else 10 minutes |
| Verify or confirm link | After the expiry it states, else 3 days |
| Sign-in or security alert | 2 days after it arrived |
| Sale or offer | When it says it ends ("ends Sunday"), else 7 days |

An update past its window never enters a digest.
It stays in your inbox and in search. List them:

```bash
mxr notices --expired
```

The digest also says how many expired since you last opened Notices.

## Copy a one-time code

A code you just asked for arrives between cuts, before any digest line
shows it, so Notices puts the newest one still in its window at the top
of the web app's briefing, with the sender's host beside its name ("Google
(accounts.google.com)") so a borrowed brand shows before you paste. Click
it, or press `y`: `y` copies the lit line's code, else that newest one. In
the TUI, `y` does the same, asking the daemon for the newest code when the
line has none.

mxr finds the code in the subject or in the body, from the words around it
and its form. It does this on your device. A code can be digits, letters or
both, and the email does not have to call it a code. For example, mxr finds
`v7R-pQ8` in "Enter v7R-pQ8 to verify your email address.", and `157 392`
alone on a line below "Enter this to finish signing in:". An order number, a
promo or gift code, a booking reference, a meeting passcode and a card's last
four digits are not sign-in codes, and mxr leaves them out. It can still miss
a code or pick a wrong number, so check the email when a code does not work. A code lasts the lifetime its email
states, else 10 minutes; a sign-in alert that carries one still stays two
days in Notices. Mail dated in the future (a sender's clock or a trick) is
not taken as the latest code.

From the command line, `mxr code` prints the newest code still in its
window, whichever folder the email is in:

```bash
mxr code --copy                   # also put it on the clipboard
mxr code --format ids | pbcopy    # the code alone
mxr code --all                    # the last day's codes, expired ones marked
```

It exits with an error when no code is current, naming the last one that
expired.

## Tune a source

```bash
mxr notices source github.com/acme/api changes-only --dry-run
mxr notices source notifications@strava.com muted
```

| Setting | The source's mail |
|---|---|
| `every-digest` | In every digest (the default) |
| `changes-only` | Only when something changed or needs a look |
| `muted` | Never in the digest; still in your inbox, Records and search |
| `breakthrough` | Every message leads Needs a look with a suggested to-do |

A source is named by the key the digest prints (the sender's domain, plus
a repository for GitHub), or by any address it sends from. The output
prints the command that puts the old setting back.

If you let go of a source in eight digests in a row without opening any
of its mail, its line asks once whether to mute it, and asks again no
sooner than a month later.

## Script it

`mxr notices --format json` prints the whole digest: the cut, the three
sections, `since`, and `selection_token`. `--format jsonl` prints one line
per source line with a `section` field (`needs_a_look`, `changed`,
`routine`, `since`). See [JSON output](/reference/json-output/#mxr-notices).

```bash
# Facts that need a look, with their source.
mxr notices --format jsonl | jq -r 'select(.section == "needs_a_look") | "\(.source_name): \(.fact)"'
```

Agents can read the digest and preview a let go over MCP with
`mxr_updates_digest` and `mxr_updates_let_go_preview`; letting go stays
with you.

## When something is not where you expect

- **A notification isn't in Notices:** run `mxr why MESSAGE_ID`. A sender
  the rules call a person goes to Messages; move it with
  `mxr sender kind ADDRESS notices`.
- **A source shows nothing:** it may be muted or changes-only. The digest
  says how many notices tuning hid.
- **A parcel vanished:** delivered parcels leave a day after delivery, and
  a parcel with no news goes quiet. See [Deliveries](/guides/deliveries/).
- **A code isn't there:** it expired. `mxr notices --expired` lists it, and
  `mxr code --all` lists the last day's codes.
