---
title: Track deliveries
description: See what packages are arriving and when, pulled automatically from your mail.
---

mxr watches incoming mail for shipping notifications, collapses the many emails of one order (confirmation → shipped → out for delivery → delivered) into a single tracked delivery, and shows you what's on the way. Detection runs automatically as mail syncs — you browse and manage the results.

## How detection works

Three stages, all local-first:

1. **Find the parcel** — an offline pass over each new message. It weighs the words of the email and decides whether it is about a parcel on its way to you, from any shop or courier and in about 30 languages. It reads the stage, the tracking number, the order number, the courier and the arrival day. `ParcelDelivery`/`Order` markup wins where the email has it. An advert, a digital purchase, a hot meal, groceries, a return, a parcel that you send, a courier rating survey, and an invoice-request reply are not deliveries. Order confirmations that only say the shop will notify you once shipped stay in `Ordered`. Working-day spans ("3 to 5 working days") and dates in several languages become an arrival day. It also reads [attached dispatch notes](#attached-dispatch-notes-are-read-too).
2. **LLM confirm + extract** (optional) — an email that the first stage is not sure about goes to your configured [LLM](/guides/llm-features/) to confirm it's really a shipment and pull out merchant, carrier, items, and ETA. An email that already makes a delivery goes there too when its stage is unclear or its items are missing. An ETA comes only from words the email itself uses (such as "arriving Thursday"), resolved against the day the email was sent, so the model never writes a date. Any tracking number the model returns is re-checked against the checksum library before it's trusted.
3. **Lifecycle** — emails are correlated (by tracking number, then merchant + order number) into one delivery. An order that ships in several parcels becomes several deliveries when the emails give different tracking numbers, shipment links or items. Its status moves forward, and at the door the latest email decides: out for delivery, missed, ready to collect or a problem. A "delivered" email resolves it automatically, also after a cancellation. A cancelled order leaves the active list after a day. Emails that you send make no delivery.

A string that merely *looks* like a tracking number inside an unrelated email (a finance code, a hosting receipt) won't create a delivery on its own.

A parcel email with no tracking number and no order number first joins an open delivery: the one in its thread, or the only one from that shop or courier within 21 days. If there is none, it makes a new delivery when the first stage is very sure, a courier sent it, or its markup describes a delivery. Otherwise it goes to the LLM step. A later email in the same thread adds the missing number to that delivery.

### Attached dispatch notes are read too

Some shops put the tracking number only in an attached PDF. When the file name, subject or preview mentions an order, a dispatch or a delivery, mxr downloads the attached PDF, text, HTML or Word file from your mail provider and reads it with the email. It does this for new mail as it arrives, and in the background for the last 90 days. Spam and trash are left out. It reads up to four files for each email.

These downloads share the switch and the limits of [Records' PDFs](/reference/config/#records). To stop them, set `records.pdf_prefetch = false`. mxr then reads only the attachments that are already on disk. A scanned PDF needs [Poppler and Tesseract](/guides/semantic-search/#scanned-pdfs-need-poppler-and-tesseract).

:::note[Detection is on by default]
Set `[deliveries].enabled = false` in your [config](/reference/config/) to turn it off. The LLM step only runs when an LLM is [configured](/guides/llm-features/); without one, the first stage decides alone. When the model's endpoint is out, a shortlisted email waits and is checked by the model once the endpoint answers again (see [background work during an outage](/guides/llm-features/#background-work-waits-out-an-endpoint-outage)).
:::

## See what's arriving

```bash
mxr deliveries list
```

What you get: a table of in-flight deliveries (status, merchant, carrier, ETA, tracking number), newest activity first. Already-delivered and dismissed rows are hidden.

Switch the slice with `--filter`:

```bash
mxr deliveries list --filter delivered    # resolved, recent
mxr deliveries list --filter all          # everything except dismissed
mxr deliveries list --filter dismissed    # false positives you hid
```

## See the parcel in its email

In the web app, an email about a parcel shows a card above the text. The card gives the current status, the arrival day and hours, the courier, the tracking number and the order number. Press **Copy tracking number** to copy it. **Track** opens the courier's page when mxr knows its address. Every email of the parcel shows the same card, so an old "dispatched" email also says when the parcel was delivered.

## Inspect one delivery

```bash
mxr deliveries --format json get DELIVERY_ID
```

What you get: the full record — `merchant`, `carrier`, `tracking_number`, `tracking_url`, `order_number`, `status`, `eta_until`, `items`, `confidence`, `source` (`schema` / `llm` / `heuristic`), and `message_ids` (the source emails that built it).

Get a delivery's id from `mxr deliveries --format json list`.

## Resolve or dismiss

A delivery resolves itself when a "delivered" email arrives. Close one out by hand, or hide a false positive:

```bash
mxr deliveries resolve DELIVERY_ID    # mark delivered/done; leaves the active list
mxr deliveries dismiss DELIVERY_ID    # hide a misfire; kept under --filter dismissed
```

Dismissing also teaches mxr. Later emails from the same address with nearly the same subject no longer make a delivery. Numbers in the subject don't count, so "Order 1041 update" and "Order 2077 update" match. An email that has a tracking number or delivery markup still gets through, unless the dismissed one had it too.

Both are non-destructive — the row and its provenance are retained. Take one back with:

```bash
mxr deliveries reopen DELIVERY_ID     # the delivery returns as it was
```

Reopening a resolved delivery also takes back what the resolve filed in Records: the record itself, or the delivery date when other mail shares that record. Reopening a dismissed one changes nothing in Records, and mxr forgets what that dismissal taught it. A resolved parcel whose own mail says it arrived cannot be reopened.

## A parcel with no news goes quiet and leaves the active list

A parcel that stops sending news is not in transit forever. Seven days
past its latest arrival date, or 14 days after its last event when it has
no arrival date, it goes quiet: `--filter active` no longer lists it, and
`--filter all` still does. Notices shows one "went quiet" line in the
digest after it happens, then lets it go.

## Parcels are trackers in Notices

[Notices](/guides/notices/) shows each parcel's current status, any available
item name and tracking or order reference, and its estimate. An earliest-only
estimate is labelled "Expected from"; a latest-arrival estimate is labelled
"Expected by". In the web app, Details reveals all available item records,
references and the reason for the update; From email opens its source message.
Pickup and delivery problems are named in the status. A parcel that moved
since the last digest is under Changed; one that didn't is routine. A
delivered parcel shows for a day, then leaves on its own. `e` does not let go of
a parcel. To end one now, dismiss it on the Deliveries page. A delivery problem,
a failed attempt or a return goes under Needs a look for a week. The line
explains when mxr cannot verify the receiver's sender verdict; `t` adds the
suggested to-do. Current live adapters hold automatic alert creation.
See [Notices](/guides/notices/).

## Backfill existing mail

The first stage checks every synced message, including the mail your first sync
downloaded. The model confirms only mail that arrived after that first sync,
so an email from your backfill that only the model could confirm creates nothing.
To have the model check older mail, scan it, previewing first:

```bash
# Preview only — no writes, no LLM calls:
mxr deliveries scan --since-days 90 --dry-run
```

What you get: `{ "scanned": 941, "created": 23, "updated": 0, "shortlisted": 44, "model_calls": 44, "dry_run": true }` — how many messages were examined, how many deliveries a real run would create, how many candidates are shortlisted, and how many of them a real run would send to the model (none while `llm.enabled` is off). A real run reports the model calls it made in the same field.

Then run it for real (the LLM step makes it slower over wide windows, so it streams to completion rather than timing out):

```bash
mxr deliveries scan --since-days 90
```

## In real life

- **What's arriving this week, soonest first:** `mxr deliveries --format json list | jq -r 'map(select(.eta_until)) | sort_by(.eta_until) | .[] | "\(.eta_until[0:10])\t\(.merchant // .carrier)\t\(.status)"'` — a date-sorted arrival board.
- **Which orders shipped but haven't landed:** `mxr deliveries --format json list --filter active | jq -r '.[] | select(.tracking_number) | "\(.merchant)\t\(.tracking_number)"'` — merchant + tracking for everything in transit.
- **Audit detection before trusting it:** `mxr deliveries scan --since-days 30 --dry-run` — see the create/shortlist counts on a known window without writing a thing.
- **Clear a stale misfire:** `mxr deliveries dismiss DELIVERY_ID` — hides the bad row and stops later emails like it. The email itself does not change.

## Agent prompts that work

```text
"Run `mxr deliveries --format json list` and tell me which packages are
arriving in the next 3 days, with merchant and carrier. Don't resolve or
dismiss anything — just report."
```

```text
"Use `mxr deliveries --format json list --filter active` to find any
delivery whose ETA has already passed but isn't marked delivered, and
list its merchant, tracking number, and source email ids from
`mxr deliveries get <id>`."
```

## Delivered orders become records in Records

When a delivery reaches delivered, its order is filed in
[Records](/guides/records/) as an order record, with the delivery date and
the delivery's emails as sources. If the shop's own emails already filed
that order number, the delivery joins that record rather than adding a
second one, so the confirmation, dispatch and delivery are one row. A
delivery with no order number becomes a record of its own. The tracker in
`mxr deliveries` stays as it was.

```bash
mxr records list --kind order
```

## In the apps

- **TUI:** press `g` then `P` for the **Deliveries** tab. `j`/`k` to move, `o`/`Enter` to open the source email inline in a split preview (`Ctrl-d`/`Ctrl-u` scroll it, `Esc` closes it), `r` to resolve, `d` to dismiss, `u` to undo the last of those, `D` to cycle the active/delivered/all filter, `R` to refresh. Opening the source email is handy for inspecting a false positive — e.g. a phishing "DHL" mail misread as a shipment — before dismissing it. See [keybindings](/reference/keybindings/).
- **Web:** the **Deliveries** page in the sidebar shows the same list with **Delivered**, **Dismiss** and **Open email** on each row. The row leaves at once; `u` or **Undo** brings it back. See [Web app](/guides/web-app/).

## See also

- [LLM features](/guides/llm-features/) — the optional confirm-and-extract step and how to configure it
- [Config](/reference/config/) — the `[deliveries]` section, the attachment limits under `[records]` and the `delivery_extraction` LLM override
- [CLI: deliveries](/reference/cli/deliveries/) — every flag
- [Security & privacy](/guides/security-and-privacy/) — detection is local; nothing is sent to carriers
