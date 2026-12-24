CREATE INDEX IF NOT EXISTS idx_calendar_invites_starts_at_utc
    ON calendar_invites(starts_at_utc);

CREATE TABLE IF NOT EXISTS calendar_events (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    message_id          TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    thread_id           TEXT NOT NULL,
    source_kind         TEXT NOT NULL,
    event_kind          TEXT NOT NULL,
    stage               TEXT NOT NULL,
    title               TEXT NOT NULL,
    starts_at_utc       INTEGER,
    ends_at_utc         INTEGER,
    starts_at_text      TEXT,
    ends_at_text        TEXT,
    tzid                TEXT,
    all_day             INTEGER NOT NULL DEFAULT 0,
    location_or_url     TEXT,
    organizer           TEXT,
    confirmation_ref    TEXT,
    needs_rsvp          INTEGER NOT NULL DEFAULT 0,
    confidence          REAL NOT NULL DEFAULT 0.0,
    uid                 TEXT NOT NULL,
    input_fingerprint   TEXT NOT NULL,
    model               TEXT,
    caldav_href         TEXT,
    caldav_etag         TEXT,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    UNIQUE(account_id, message_id)
);

CREATE INDEX IF NOT EXISTS idx_calendar_events_account_starts
    ON calendar_events(account_id, starts_at_utc);

CREATE INDEX IF NOT EXISTS idx_calendar_events_uid
    ON calendar_events(account_id, uid);
