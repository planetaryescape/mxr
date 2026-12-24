# CalDAV write-back for classified and ICS calendar events

## Problem

`mxr` detects and classifies dated calendar events from `.ics` invites, schema.org reservations, and natural-language emails, and exports RFC 5545 `.ics` files for manual import. Users who rely on an external CalDAV server (Fastmail, iCloud, Nextcloud, Radicale, Google CalDAV) still have to import `.ics` files by hand and cannot sync RSVP state or updates back to their primary calendar.

## Planned scope

- Add an opt-in CalDAV calendar target per account or profile (URL, credentials in `mxr-keychain`, dry-run preview before first write).
- Reuse `calendar_events.uid`, `calendar_events.caldav_href`, `calendar_events.caldav_etag`, `starts_at_utc`, `ends_at_utc`, `tzid`, `all_day`, and `mail_events::render_event_ics` for idempotent `PUT` / `If-Match` / `DELETE` sync.
- Enforce D-CAL-006: no silent calendar mutations on unverified invites. Require explicit user confirmation or an opt-in rule scoped to confirmed or accepted events.
- Keep CalDAV sync behind a separate transport adapter so `mxr-core` and mail sync providers remain provider-agnostic.
