use crate::decode_id;
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use sqlx::Row;

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarEventRecord {
    pub id: String,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub source_kind: String,
    pub event_kind: String,
    pub stage: String,
    pub title: String,
    pub starts_at_utc: Option<DateTime<Utc>>,
    pub ends_at_utc: Option<DateTime<Utc>>,
    pub starts_at_text: Option<String>,
    pub ends_at_text: Option<String>,
    pub tzid: Option<String>,
    pub all_day: bool,
    pub location_or_url: Option<String>,
    pub organizer: Option<String>,
    pub confirmation_ref: Option<String>,
    pub needs_rsvp: bool,
    pub confidence: f64,
    pub uid: String,
    pub input_fingerprint: String,
    pub model: Option<String>,
    pub caldav_href: Option<String>,
    pub caldav_etag: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl super::Store {
    pub async fn upsert_calendar_event(
        &self,
        record: &CalendarEventRecord,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO calendar_events (
                 id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                 title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                 all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                 confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                 created_at, updated_at
             ) VALUES (
                 ?, ?, ?, ?, ?, ?, ?,
                 ?, ?, ?, ?, ?, ?,
                 ?, ?, ?, ?, ?,
                 ?, ?, ?, ?, ?, ?,
                 ?, ?
             )
             ON CONFLICT(account_id, message_id) DO UPDATE SET
                 thread_id = excluded.thread_id,
                 source_kind = excluded.source_kind,
                 event_kind = excluded.event_kind,
                 stage = excluded.stage,
                 title = excluded.title,
                 starts_at_utc = excluded.starts_at_utc,
                 ends_at_utc = excluded.ends_at_utc,
                 starts_at_text = excluded.starts_at_text,
                 ends_at_text = excluded.ends_at_text,
                 tzid = excluded.tzid,
                 all_day = excluded.all_day,
                 location_or_url = excluded.location_or_url,
                 organizer = excluded.organizer,
                 confirmation_ref = excluded.confirmation_ref,
                 needs_rsvp = excluded.needs_rsvp,
                 confidence = excluded.confidence,
                 uid = excluded.uid,
                 input_fingerprint = excluded.input_fingerprint,
                 model = excluded.model,
                 caldav_href = COALESCE(excluded.caldav_href, calendar_events.caldav_href),
                 caldav_etag = COALESCE(excluded.caldav_etag, calendar_events.caldav_etag),
                 updated_at = excluded.updated_at",
        )
        .bind(&record.id)
        .bind(record.account_id.as_str())
        .bind(record.message_id.as_str())
        .bind(record.thread_id.as_str())
        .bind(&record.source_kind)
        .bind(&record.event_kind)
        .bind(&record.stage)
        .bind(&record.title)
        .bind(record.starts_at_utc.map(|t| t.timestamp()))
        .bind(record.ends_at_utc.map(|t| t.timestamp()))
        .bind(&record.starts_at_text)
        .bind(&record.ends_at_text)
        .bind(&record.tzid)
        .bind(i64::from(record.all_day))
        .bind(&record.location_or_url)
        .bind(&record.organizer)
        .bind(&record.confirmation_ref)
        .bind(i64::from(record.needs_rsvp))
        .bind(record.confidence)
        .bind(&record.uid)
        .bind(&record.input_fingerprint)
        .bind(&record.model)
        .bind(&record.caldav_href)
        .bind(&record.caldav_etag)
        .bind(record.created_at)
        .bind(record.updated_at)
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn get_calendar_event_for_message(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<CalendarEventRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                    title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                    all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                    confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                    created_at, updated_at
             FROM calendar_events
             WHERE message_id = ?
             LIMIT 1",
        )
        .bind(message_id.as_str())
        .fetch_optional(self.reader())
        .await?;
        row.map(row_to_calendar_event).transpose()
    }

    pub async fn list_calendar_events(
        &self,
        limit: u32,
        account_id: Option<&AccountId>,
        since_utc: Option<DateTime<Utc>>,
    ) -> Result<Vec<CalendarEventRecord>, sqlx::Error> {
        let since_ts = since_utc.map(|t| t.timestamp());
        let rows =
            match (account_id, since_ts) {
                (Some(account_id), Some(since)) => sqlx::query(
                    "SELECT id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                            title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                            all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                            confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                            created_at, updated_at
                     FROM calendar_events
                     WHERE account_id = ?
                       AND (starts_at_utc IS NULL OR COALESCE(ends_at_utc, starts_at_utc) >= ?)
                     ORDER BY COALESCE(starts_at_utc, updated_at) ASC
                     LIMIT ?",
                )
                .bind(account_id.as_str())
                .bind(since)
                .bind(i64::from(limit))
                .fetch_all(self.reader())
                .await?,
                (Some(account_id), None) => sqlx::query(
                    "SELECT id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                            title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                            all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                            confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                            created_at, updated_at
                     FROM calendar_events
                     WHERE account_id = ?
                     ORDER BY COALESCE(starts_at_utc, updated_at) DESC
                     LIMIT ?",
                )
                .bind(account_id.as_str())
                .bind(i64::from(limit))
                .fetch_all(self.reader())
                .await?,
                (None, Some(since)) => sqlx::query(
                    "SELECT id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                            title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                            all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                            confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                            created_at, updated_at
                     FROM calendar_events
                     WHERE starts_at_utc IS NULL OR COALESCE(ends_at_utc, starts_at_utc) >= ?
                     ORDER BY COALESCE(starts_at_utc, updated_at) ASC
                     LIMIT ?",
                )
                .bind(since)
                .bind(i64::from(limit))
                .fetch_all(self.reader())
                .await?,
                (None, None) => sqlx::query(
                    "SELECT id, account_id, message_id, thread_id, source_kind, event_kind, stage,
                            title, starts_at_utc, ends_at_utc, starts_at_text, ends_at_text, tzid,
                            all_day, location_or_url, organizer, confirmation_ref, needs_rsvp,
                            confidence, uid, input_fingerprint, model, caldav_href, caldav_etag,
                            created_at, updated_at
                     FROM calendar_events
                     ORDER BY COALESCE(starts_at_utc, updated_at) DESC
                     LIMIT ?",
                )
                .bind(i64::from(limit))
                .fetch_all(self.reader())
                .await?,
            };
        rows.into_iter().map(row_to_calendar_event).collect()
    }

    pub async fn list_recent_calendar_candidate_ids(
        &self,
        account_id: &AccountId,
        since_utc: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT m.id
             FROM messages m
             LEFT JOIN calendar_events ce
               ON ce.account_id = m.account_id AND ce.message_id = m.id
             WHERE m.account_id = ?
               AND m.direction = 'inbound'
               AND (m.flags & 48) = 0
               AND m.date >= ?
               AND ce.message_id IS NULL
             ORDER BY m.date DESC
             LIMIT ?",
        )
        .bind(account_id.as_str())
        .bind(since_utc.timestamp())
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|row| decode_id(row.try_get::<&str, _>("id")?))
            .collect()
    }
}

fn row_to_calendar_event(row: sqlx::sqlite::SqliteRow) -> Result<CalendarEventRecord, sqlx::Error> {
    let starts_ts: Option<i64> = row.try_get("starts_at_utc")?;
    let ends_ts: Option<i64> = row.try_get("ends_at_utc")?;
    Ok(CalendarEventRecord {
        id: row.try_get("id")?,
        account_id: decode_id(row.try_get::<&str, _>("account_id")?)?,
        message_id: decode_id(row.try_get::<&str, _>("message_id")?)?,
        thread_id: decode_id(row.try_get::<&str, _>("thread_id")?)?,
        source_kind: row.try_get("source_kind")?,
        event_kind: row.try_get("event_kind")?,
        stage: row.try_get("stage")?,
        title: row.try_get("title")?,
        starts_at_utc: starts_ts.and_then(|s| DateTime::from_timestamp(s, 0)),
        ends_at_utc: ends_ts.and_then(|s| DateTime::from_timestamp(s, 0)),
        starts_at_text: row.try_get("starts_at_text")?,
        ends_at_text: row.try_get("ends_at_text")?,
        tzid: row.try_get("tzid")?,
        all_day: row.try_get::<i64, _>("all_day")? != 0,
        location_or_url: row.try_get("location_or_url")?,
        organizer: row.try_get("organizer")?,
        confirmation_ref: row.try_get("confirmation_ref")?,
        needs_rsvp: row.try_get::<i64, _>("needs_rsvp")? != 0,
        confidence: row.try_get("confidence")?,
        uid: row.try_get("uid")?,
        input_fingerprint: row.try_get("input_fingerprint")?,
        model: row.try_get("model")?,
        caldav_href: row.try_get("caldav_href")?,
        caldav_etag: row.try_get("caldav_etag")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use mxr_core::types::{Address, Envelope, MessageFlags};

    #[tokio::test]
    async fn upserts_and_lists_unified_calendar_events_with_caldav_hooks() {
        let store = Store::in_memory().await.unwrap();
        let account = crate::test_fixtures::test_account();
        store.insert_account(&account).await.unwrap();

        let msg_id = MessageId::from_provider_id("test", "cal-ev-1");
        let thread_id = ThreadId::from_provider_id("test", "cal-ev-thread-1");
        let env = Envelope {
            id: msg_id.clone(),
            account_id: account.id.clone(),
            provider_id: "cal-ev-1".into(),
            thread_id: thread_id.clone(),
            message_id_header: None,
            in_reply_to: None,
            references: Vec::new(),
            from: Address {
                name: Some("Clinic".into()),
                email: "appointments@clinic.example".into(),
            },
            to: vec![Address {
                name: None,
                email: "user@example.com".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Dentist check-up confirmed".into(),
            date: Utc::now(),
            flags: MessageFlags::empty(),
            snippet: String::new(),
            has_attachments: false,
            size_bytes: 120,
            unsubscribe: mxr_core::types::UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 10,
            label_provider_ids: Vec::new(),
            keywords: std::collections::BTreeSet::new(),
        };
        store.upsert_envelope(&env).await.unwrap();

        let start = DateTime::parse_from_rfc3339("2026-07-01T09:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let now = Utc::now().timestamp();
        let rec = CalendarEventRecord {
            id: "ev-1".into(),
            account_id: account.id.clone(),
            message_id: msg_id.clone(),
            thread_id,
            source_kind: "classified".into(),
            event_kind: "appointment".into(),
            stage: "confirmed".into(),
            title: "Dentist check-up".into(),
            starts_at_utc: Some(start),
            ends_at_utc: Some(start + chrono::Duration::hours(1)),
            starts_at_text: Some("1 Jul 2026 09:00".into()),
            ends_at_text: None,
            tzid: Some("Europe/London".into()),
            all_day: false,
            location_or_url: Some("12 High Street".into()),
            organizer: Some("Clifton Dental".into()),
            confirmation_ref: Some("APT-42".into()),
            needs_rsvp: false,
            confidence: 0.94,
            uid: "mxr-ev-1@mxr.local".into(),
            input_fingerprint: "fp-1".into(),
            model: None,
            caldav_href: Some("/calendars/me/ev-1.ics".into()),
            caldav_etag: Some("\"etag-1\"".into()),
            created_at: now,
            updated_at: now,
        };
        store.upsert_calendar_event(&rec).await.unwrap();

        let fetched = store
            .get_calendar_event_for_message(&msg_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.title, "Dentist check-up");
        assert_eq!(fetched.caldav_etag.as_deref(), Some("\"etag-1\""));

        let upcoming = store
            .list_calendar_events(
                10,
                Some(&account.id),
                Some(start - chrono::Duration::hours(1)),
            )
            .await
            .unwrap();
        assert_eq!(upcoming.len(), 1);
    }
}
