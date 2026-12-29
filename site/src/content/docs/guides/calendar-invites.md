---
title: Handle calendar invites and events
description: Find invites, bookings and appointments in mail, RSVP safely, and export .ics files.
---

Handle meeting invites and dated events without leaving mxr. mxr parses
`text/calendar` parts and `.ics` attachments from stored mail, classifies
bookings, appointments and tickets from ordinary mail, shows them in the
TUI, web, desktop, iOS and Raycast clients, lets you find invite-bearing
messages with search, exports `.ics` files, and sends standards-based iMIP
replies after a dry-run preview.

## See what mxr found

List recent invites before acting on any one message.

```bash
mxr invites list --limit 20
```

What you get: a table of invite-bearing messages with the summary,
method, UID, sequence, organizer, start time, location, attendee state,
and parser warnings.

Use JSON when you are building a script or checking parser output.

```bash
mxr invites list --limit 20 --format json \
  | jq -r '.[] | "\(.message_id)\t\(.metadata.summary // "(no title)")"'
```

## List bookings and appointments too

`mxr invites events` covers more than invites. It also lists flights, hotel
and restaurant bookings, appointments and tickets that mxr found in ordinary
mail.

```bash
mxr invites events --limit 20
```

What you get: one entry per message with the title, kind, stage, message ID
and any time, place, organizer or booking reference mxr found. The latest
start time comes first, so an event next month is above one tomorrow.

Pass a Unix timestamp to see what is still ahead, soonest first. Events with
no known start time stay in this list.

```bash
mxr invites events --since-utc "$(date +%s)" --format json \
  | jq -r '.[] | select(.starts_at_utc)
           | "\(.starts_at_utc | todate)\t\(.event_kind)\t\(.title)"'
```

mxr checks mail you received in the last 30 days, except trash and spam, in
background batches after a sync. A new booking can take a moment to appear.

Three sources feed the list. An entry's `source_kind` in JSON names its own:

- `ics`: a calendar part or `.ics` attachment.
- `schema_org`: booking details the sender put in the HTML for machines.
- `classified`: words in the message, such as "your appointment is
  confirmed". These entries can be wrong, and often have no start time.

This works without a model. If you turn on the `commitments` model feature,
mxr also asks it to find the date of a `classified` event that has none, for
mail that arrived in the last day. See
[LLM features](/guides/llm-features/#know-what-each-request-sends-and-where)
for what that request contains.

## Add an event to your calendar

Export one message's event as an `.ics` file, then open the file in your
calendar app.

```bash
mxr invites ics MESSAGE_ID --out event.ics --format table
```

What you get: `Wrote event.ics` and its size. An existing file at that path
is overwritten. If the message holds a real invite, you get the sender's
original calendar data. Otherwise mxr builds the event, and assumes one hour
when the email gives no end time.

Use `--out` instead of a shell redirect. Without a terminal, the default
output is JSON, so `> event.ics` would save JSON.

`Calendar event has no resolved start timestamp` means mxr found the event
but not when it starts. Add that one to your calendar by hand. By default mxr
never writes to your calendar itself.

## Connected CalDAV calendar and write-back

If you want to view events from a CalDAV calendar (Zoho Calendar, Fastmail,
iCloud, Radicale, Nextcloud, Baikal) alongside your mail invites and detected
events, or push and remove detected events directly in that calendar, opt in
by connecting one calendar collection URL:

```bash
mxr invites caldav connect --url https://caldav.example.com/dav/calendars/user/default/ --username you@example.com
```

mxr prompts for your password or app password (or reads it from stdin when
piped), verifies the endpoint with `OPTIONS`/`PROPFIND`, stores the URL and
username in `[calendar]` in `config.toml`, and stores the password only in
your local secrets store.

List events from the connected CalDAV calendar (optionally bounded by Unix
second timestamps):

```bash
mxr invites caldav events --limit 50
mxr invites caldav events --start-utc "$(date +%s)" --limit 50 --format json
```

Always preview with `--dry-run` before pushing or removing an event. mxr
never mutates your CalDAV calendar in the background.

```bash
mxr invites caldav push MESSAGE_ID --dry-run
mxr invites caldav push MESSAGE_ID
mxr invites caldav delete MESSAGE_ID --dry-run
mxr invites caldav delete MESSAGE_ID
mxr invites caldav status
mxr invites caldav disconnect
```

Pushes use `If-None-Match: *` on create and `If-Match: <etag>` on update or
delete so concurrent edits on your calendar server are not silently
overwritten. Pass `--force` only when you intend to overwrite a remote edit.

You can also view your unified calendar (connected CalDAV events, mail invites,
and detected bookings) and export `.ics` files from the other clients:

- TUI: open Calendar (`g v`) to browse connected CalDAV events, invites, and
  detected bookings, or press `x` on a mail row to save its `.ics` file to
  your Downloads folder.
- Web and Desktop apps: open **Calendar** (`g v`) to switch between Month,
  Week, Agenda, and Invites views, filter by source, and click **Download .ics**.
- iOS app: open **Calendar** to browse the month grid or switch to Invites,
  and tap **Export .ics** to open the system share sheet.
- Raycast: run **Calendar** to view connected CalDAV events, invites, and
  detected events, or choose **Save .ics to Downloads** or **Copy .ics**.

## Inspect one invite

Show the normalized invite attached to a message before deciding.

```bash
mxr invite show MESSAGE_ID --format json
```

What you get: one object with `message_id`, local invite row metadata,
and the parsed calendar metadata: `method`, `uid`, `sequence`,
`recurrence_id`, `starts_at`, `ends_at`, `organizer`, `attendees`,
`rrule`, `raw_ics`, and `warnings`.

For a quick terminal read, omit JSON.

```bash
mxr invite show MESSAGE_ID
```

## Reply safely

Always dry-run before sending. The dry-run builds the exact iMIP
`METHOD:REPLY` body and calendar part, but does not contact the provider.

```bash
mxr invite reply MESSAGE_ID accept --dry-run --format json
```

What you get: a preview with the attendee address mxr matched, organizer
address, generated subject/body, generated `text/calendar` reply, and any
warnings.

Send only after the preview looks right.

```bash
mxr invite reply MESSAGE_ID accept
```

Use the same path for maybe or no.

```bash
mxr invite reply MESSAGE_ID tentative --dry-run
mxr invite reply MESSAGE_ID decline --dry-run
```

## Find invite mail

Calendar invites are indexed as a search filter.

```bash
mxr search 'has:calendar newer_than:30d' --format ids
```

What you get: one message ID per invite-bearing message, ready to pass to
`mxr invite show`, `mxr thread`, or an fzf picker.

Aliases are available when you think in email-app language.

```bash
mxr search 'has:invite' --format ids
mxr search 'has:invites from:alice@example.com' --format json
```

## Backfill after upgrade

New syncs persist invite rows automatically. If you already had invite
mail in SQLite before upgrading, backfill from stored body metadata.

```bash
mxr invites backfill --format json
```

What you get: a count of invite rows restored from existing message
bodies, plus rows whose times mxr could now convert to UTC. One run handles
up to 500 of each kind of repair. The daemon also repairs missing times and
unread `.ics` attachments in the background, so you only need this command
to speed that up.

Check the result with search.

```bash
mxr search 'has:calendar' --format ids | head
```

## In real life

### Prepare for today's meetings

```bash
mxr search 'has:calendar newer_than:7d' --format json \
  | jq -r '.results[] | "\(.date)\t\(.from)\t\(.subject)"'
```

What you get: a small agenda-like list from mail, useful when the
calendar app is not the system of record.

### Review every pending RSVP

```bash
mxr invites list --format jsonl \
  | jq -r 'select((.metadata.attendees // [])[]?.partstat == "NEEDS-ACTION")
           | .message_id' \
  | while IFS= read -r id; do
      mxr invite show "$id"
    done
```

What you get: each invite that still needs action, expanded one at a time
so you can decide deliberately.

### Let fzf pick the meeting

```bash
mxr invites list --format jsonl \
  | jq -r '"\(.message_id)\t\(.metadata.starts_at // "")\t\(.metadata.summary // "(no title)")"' \
  | fzf --delimiter='\t' --with-nth=2,3 \
  | cut -f1 \
  | xargs -I{} mxr invite show {}
```

What you get: an interactive invite picker keyed by time and summary.

## Agent prompts that work

```text
"Find calendar invites from the last 30 days. Use `mxr search
'has:calendar newer_than:30d' --format ids`, inspect each with
`mxr invite show`, and do not RSVP without showing me
`mxr invite reply MESSAGE_ID <action> --dry-run --format json` first."
```

```bash
mxr invite reply MESSAGE_ID accept --dry-run --format json
```

## In the apps

Calendar events and invites share one dedicated surface across the clients.
Rows are event-centric (when, summary, organizer, and RSVP status), backed by
the local invite table, mail-detected events, and any connected CalDAV
calendar. All surfaces read the same daemon requests (`ListInvites`,
`ListCalendarEvents`, and `ListCalDavEvents`), so events match across the CLI,
TUI, web, desktop, iOS, and Raycast clients.

- **TUI:** open **Calendar** (`g v`) from the sidebar to browse connected
  CalDAV events, invites, and detected bookings. Use `j`/`k` to move, `i a`
  accept, `i m` tentative, `i d` decline, `i A`/`i M`/`i D` to reply with a
  comment, `x` to export `.ics`, `Enter`/`o` to open the underlying message,
  and `h` to return to the sidebar. An RSVP sends after a short window; press
  `u` to undo before it goes out. See
  [keybindings](/reference/keybindings/#calendar-invites).
- **Web and Desktop:** select **Calendar** in the sidebar (or press `g v`) to
  open `/invites`. Switch between **Month**, **Week**, **Agenda**, and
  **Invites** views, and filter by source with **All**, **CalDAV**,
  **Invites**, and **From mail**. Invites offer inline Accept, Maybe, and
  Decline buttons plus a "with a note" option in the row menu. Rows with a
  known start time offer **Download calendar file** to export `.ics`. When a
  CalDAV calendar is connected, adding, updating, or removing an event previews
  the change and asks for confirmation before writing to the server. See
  [Web app](/guides/web-app/#calendar-invites-page).

## See also

- [Search workflow](/guides/search/)
- [Pre-send safety](/guides/pre-send-safety/)
- [Web app](/guides/web-app/#calendar-invites-page)
- [CLI: mxr invite](/reference/cli/invite/)
- [CLI: mxr invites](/reference/cli/invites/)
- [JSON output schemas](/reference/json-output/)

```bash
mxr invites list --limit 5
```
