use crate::{decode_id, decode_json, encode_json};
use chrono::Utc;
use mxr_core::id::{AccountId, CalendarInviteId, MessageId};
use mxr_core::types::{CalendarMetadata, MessageMetadata};
use sqlx::Row;

#[derive(Debug, Clone)]
pub struct CalendarInviteRecord {
    pub id: CalendarInviteId,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub metadata: CalendarMetadata,
    pub created_at: i64,
    pub updated_at: i64,
}

impl super::Store {
    pub async fn get_calendar_invite_for_message(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<CalendarInviteRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, account_id, message_id, metadata_json, created_at, updated_at
             FROM calendar_invites
             WHERE message_id = ?
             ORDER BY updated_at DESC
             LIMIT 1",
        )
        .bind(message_id.as_str())
        .fetch_optional(self.reader())
        .await?;

        row.map(row_to_calendar_invite_record).transpose()
    }

    pub async fn list_calendar_invites(
        &self,
        limit: u32,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<CalendarInviteRecord>, sqlx::Error> {
        let rows = if let Some(account_id) = account_id {
            sqlx::query(
                "SELECT ci.id, ci.account_id, ci.message_id, ci.metadata_json, ci.created_at, ci.updated_at,
                        EXISTS (
                            SELECT 1 FROM calendar_invites earlier
                            WHERE earlier.account_id = ci.account_id
                              AND earlier.message_id != ci.message_id
                              AND NULLIF(ci.uid, '') IS NOT NULL
                              AND earlier.uid = ci.uid
                              AND COALESCE(earlier.recurrence_id, '') = COALESCE(ci.recurrence_id, '')
                              AND (
                                  (NULLIF(ci.organizer_email, '') IS NULL AND NULLIF(earlier.organizer_email, '') IS NULL)
                                  OR (NULLIF(ci.organizer_email, '') IS NOT NULL AND earlier.organizer_email = ci.organizer_email COLLATE NOCASE)
                              )
                              AND COALESCE(earlier.sequence, 0) < COALESCE(ci.sequence, 0)
                        ) AS has_earlier_sequence
                 FROM calendar_invites ci
                 WHERE ci.account_id = ?
                   AND (
                       NULLIF(ci.uid, '') IS NULL
                       OR UPPER(COALESCE(ci.method, '')) = 'REPLY'
                       OR NOT EXISTS (
                           SELECT 1 FROM calendar_invites newer
                           WHERE newer.account_id = ci.account_id
                             AND newer.message_id != ci.message_id
                             AND newer.uid = ci.uid
                             AND COALESCE(newer.recurrence_id, '') = COALESCE(ci.recurrence_id, '')
                             AND (
                                 (NULLIF(ci.organizer_email, '') IS NULL AND NULLIF(newer.organizer_email, '') IS NULL)
                                 OR (NULLIF(ci.organizer_email, '') IS NOT NULL AND newer.organizer_email = ci.organizer_email COLLATE NOCASE)
                             )
                             AND UPPER(COALESCE(newer.method, '')) IN ('REQUEST', 'CANCEL')
                             AND (
                                 COALESCE(newer.sequence, 0) > COALESCE(ci.sequence, 0)
                                 OR (
                                     COALESCE(newer.sequence, 0) = COALESCE(ci.sequence, 0)
                                     AND UPPER(COALESCE(newer.method, '')) = 'CANCEL'
                                     AND UPPER(COALESCE(ci.method, '')) != 'CANCEL'
                                 )
                             )
                       )
                   )
                 ORDER BY COALESCE(ci.starts_at_utc, ci.updated_at) DESC
                 LIMIT ?",
            )
            .bind(account_id.as_str())
            .bind(limit as i64)
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(
                "SELECT ci.id, ci.account_id, ci.message_id, ci.metadata_json, ci.created_at, ci.updated_at,
                        EXISTS (
                            SELECT 1 FROM calendar_invites earlier
                            WHERE earlier.account_id = ci.account_id
                              AND earlier.message_id != ci.message_id
                              AND NULLIF(ci.uid, '') IS NOT NULL
                              AND earlier.uid = ci.uid
                              AND COALESCE(earlier.recurrence_id, '') = COALESCE(ci.recurrence_id, '')
                              AND (
                                  (NULLIF(ci.organizer_email, '') IS NULL AND NULLIF(earlier.organizer_email, '') IS NULL)
                                  OR (NULLIF(ci.organizer_email, '') IS NOT NULL AND earlier.organizer_email = ci.organizer_email COLLATE NOCASE)
                              )
                              AND COALESCE(earlier.sequence, 0) < COALESCE(ci.sequence, 0)
                        ) AS has_earlier_sequence
                 FROM calendar_invites ci
                 WHERE (
                     NULLIF(ci.uid, '') IS NULL
                     OR UPPER(COALESCE(ci.method, '')) = 'REPLY'
                     OR NOT EXISTS (
                         SELECT 1 FROM calendar_invites newer
                         WHERE newer.account_id = ci.account_id
                           AND newer.message_id != ci.message_id
                           AND newer.uid = ci.uid
                           AND COALESCE(newer.recurrence_id, '') = COALESCE(ci.recurrence_id, '')
                           AND (
                               (NULLIF(ci.organizer_email, '') IS NULL AND NULLIF(newer.organizer_email, '') IS NULL)
                               OR (NULLIF(ci.organizer_email, '') IS NOT NULL AND newer.organizer_email = ci.organizer_email COLLATE NOCASE)
                           )
                           AND UPPER(COALESCE(newer.method, '')) IN ('REQUEST', 'CANCEL')
                           AND (
                               COALESCE(newer.sequence, 0) > COALESCE(ci.sequence, 0)
                               OR (
                                   COALESCE(newer.sequence, 0) = COALESCE(ci.sequence, 0)
                                   AND UPPER(COALESCE(newer.method, '')) = 'CANCEL'
                                   AND UPPER(COALESCE(ci.method, '')) != 'CANCEL'
                               )
                           )
                     )
                 )
                 ORDER BY COALESCE(ci.starts_at_utc, ci.updated_at) DESC
                 LIMIT ?",
            )
            .bind(limit as i64)
            .fetch_all(self.reader())
            .await?
        };

        rows.into_iter()
            .map(|row| {
                let has_earlier: bool = row.try_get::<i64, _>("has_earlier_sequence")? != 0;
                let mut record = row_to_calendar_invite_record(row)?;
                if has_earlier {
                    record.metadata.is_update = true;
                }
                Ok(record)
            })
            .collect()
    }

    pub async fn update_calendar_invite_partstat(
        &self,
        message_id: &MessageId,
        attendee_email: &str,
        partstat: &str,
    ) -> Result<(), sqlx::Error> {
        let Some(mut invite) = self.get_calendar_invite_for_message(message_id).await? else {
            return Ok(());
        };
        for attendee in &mut invite.metadata.attendees {
            if attendee.email.eq_ignore_ascii_case(attendee_email) {
                attendee.partstat = Some(partstat.to_string());
            }
        }
        let metadata_json = encode_json(&invite.metadata)?;
        let updated_at = Utc::now().timestamp();
        sqlx::query(
            "UPDATE calendar_invites
             SET metadata_json = ?, current_partstat = ?, updated_at = ?
             WHERE id = ?",
        )
        .bind(metadata_json)
        .bind(partstat)
        .bind(updated_at)
        .bind(invite.id.as_str())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn calendar_invite_has_newer_sequence(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
        uid: &str,
        recurrence_id: Option<&str>,
        sequence: Option<i64>,
    ) -> Result<bool, sqlx::Error> {
        let current_sequence = sequence.unwrap_or(0);
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)
             FROM calendar_invites
             WHERE account_id = ?
               AND message_id != ?
               AND uid = ?
               AND COALESCE(recurrence_id, '') = COALESCE(?, '')
               AND COALESCE(sequence, 0) > ?",
        )
        .bind(account_id.as_str())
        .bind(message_id.as_str())
        .bind(uid)
        .bind(recurrence_id)
        .bind(current_sequence)
        .fetch_one(self.reader())
        .await?;
        Ok(count > 0)
    }

    /// True iff a stored invite exists for the same `(account_id, uid,
    /// recurrence_id)` with a *lower* sequence than the one given — i.e.
    /// this invite is an update/reschedule of a prior REQUEST. Used to fill
    /// `CalendarMetadata.is_update`.
    pub async fn calendar_invite_has_earlier_sequence(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
        uid: &str,
        recurrence_id: Option<&str>,
        sequence: Option<i64>,
    ) -> Result<bool, sqlx::Error> {
        let current_sequence = sequence.unwrap_or(0);
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)
             FROM calendar_invites
             WHERE account_id = ?
               AND message_id != ?
               AND uid = ?
               AND COALESCE(recurrence_id, '') = COALESCE(?, '')
               AND COALESCE(sequence, 0) < ?",
        )
        .bind(account_id.as_str())
        .bind(message_id.as_str())
        .bind(uid)
        .bind(recurrence_id)
        .bind(current_sequence)
        .fetch_one(self.reader())
        .await?;
        Ok(count > 0)
    }

    pub async fn calendar_invite_has_different_organizer(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
        uid: &str,
        recurrence_id: Option<&str>,
        organizer_email: &str,
    ) -> Result<bool, sqlx::Error> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)
             FROM calendar_invites
             WHERE account_id = ?
               AND message_id != ?
               AND uid = ?
               AND COALESCE(recurrence_id, '') = COALESCE(?, '')
               AND organizer_email IS NOT NULL
               AND LOWER(organizer_email) != LOWER(?)",
        )
        .bind(account_id.as_str())
        .bind(message_id.as_str())
        .bind(uid)
        .bind(recurrence_id)
        .bind(organizer_email)
        .fetch_one(self.reader())
        .await?;
        Ok(count > 0)
    }

    pub async fn backfill_calendar_invites_from_bodies(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<u64, sqlx::Error> {
        let rows = if let Some(account_id) = account_id {
            sqlx::query(
                "SELECT bodies.message_id, bodies.metadata_json
                 FROM bodies
                 JOIN messages ON messages.id = bodies.message_id
                 WHERE bodies.metadata_json LIKE '%\"calendar\"%' AND messages.account_id = ?",
            )
            .bind(account_id.as_str())
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(
                "SELECT message_id, metadata_json
                 FROM bodies
                 WHERE metadata_json LIKE '%\"calendar\"%'",
            )
            .fetch_all(self.reader())
            .await?
        };

        let mut backfilled = 0;
        for row in rows {
            let message_id: MessageId = decode_id(row.try_get::<&str, _>("message_id")?)?;
            let metadata_json: String = row.try_get("metadata_json")?;
            let metadata: MessageMetadata = decode_json(&metadata_json)?;
            if let Some(calendar) = metadata.calendar.as_ref() {
                self.replace_calendar_invite_for_body(&message_id, Some(calendar))
                    .await?;
                backfilled += 1;
            }
        }
        Ok(backfilled)
    }

    pub async fn list_unparsed_calendar_attachments(
        &self,
        account_id: Option<&AccountId>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<(AccountId, MessageId, String, String, Option<String>)>, sqlx::Error> {
        let rows = if let Some(account_id) = account_id {
            sqlx::query(
                "SELECT m.account_id, m.id AS message_id, m.provider_id AS msg_provider_id,
                        a.provider_id AS att_provider_id, a.local_path
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 LEFT JOIN calendar_invites c ON c.message_id = a.message_id
                 WHERE m.account_id = ?
                   AND c.message_id IS NULL
                   AND (
                       LOWER(a.filename) LIKE '%.ics'
                       OR LOWER(a.mime_type) LIKE 'text/calendar%'
                       OR LOWER(a.mime_type) = 'application/ics'
                   )
                 ORDER BY m.date DESC, a.id ASC
                 LIMIT ? OFFSET ?",
            )
            .bind(account_id.as_str())
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(
                "SELECT m.account_id, m.id AS message_id, m.provider_id AS msg_provider_id,
                        a.provider_id AS att_provider_id, a.local_path
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 LEFT JOIN calendar_invites c ON c.message_id = a.message_id
                 WHERE c.message_id IS NULL
                   AND (
                       LOWER(a.filename) LIKE '%.ics'
                       OR LOWER(a.mime_type) LIKE 'text/calendar%'
                       OR LOWER(a.mime_type) = 'application/ics'
                   )
                 ORDER BY m.date DESC, a.id ASC
                 LIMIT ? OFFSET ?",
            )
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.reader())
            .await?
        };

        rows.into_iter()
            .map(|row| {
                Ok((
                    decode_id(row.try_get::<&str, _>("account_id")?)?,
                    decode_id(row.try_get::<&str, _>("message_id")?)?,
                    row.try_get::<String, _>("msg_provider_id")?,
                    row.try_get::<String, _>("att_provider_id")?,
                    row.try_get::<Option<String>, _>("local_path")?,
                ))
            })
            .collect()
    }

    pub async fn list_calendar_invites_missing_utc(
        &self,
        account_id: Option<&AccountId>,
        limit: u32,
    ) -> Result<Vec<CalendarInviteRecord>, sqlx::Error> {
        let rows = if let Some(account_id) = account_id {
            sqlx::query(
                "SELECT id, account_id, message_id, metadata_json, created_at, updated_at
                 FROM calendar_invites
                 WHERE account_id = ?
                   AND starts_at_utc IS NULL
                   AND (starts_at IS NOT NULL OR raw_ics IS NOT NULL)
                 ORDER BY updated_at DESC
                 LIMIT ?",
            )
            .bind(account_id.as_str())
            .bind(limit as i64)
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(
                "SELECT id, account_id, message_id, metadata_json, created_at, updated_at
                 FROM calendar_invites
                 WHERE starts_at_utc IS NULL
                   AND (starts_at IS NOT NULL OR raw_ics IS NOT NULL)
                 ORDER BY updated_at DESC
                 LIMIT ?",
            )
            .bind(limit as i64)
            .fetch_all(self.reader())
            .await?
        };
        rows.into_iter()
            .map(row_to_calendar_invite_record)
            .collect()
    }

    pub async fn update_calendar_invite_metadata(
        &self,
        message_id: &MessageId,
        calendar: &CalendarMetadata,
    ) -> Result<(), sqlx::Error> {
        self.replace_calendar_invite_for_body(message_id, Some(calendar))
            .await
    }

    pub async fn update_calendar_invite_times(
        &self,
        message_id: &MessageId,
        tzid: Option<&str>,
        all_day: bool,
        starts_at_utc: Option<chrono::DateTime<Utc>>,
        ends_at_utc: Option<chrono::DateTime<Utc>>,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        let row = sqlx::query(
            "SELECT id, metadata_json
             FROM calendar_invites
             WHERE message_id = ? AND starts_at_utc IS NULL
             ORDER BY updated_at DESC
             LIMIT 1",
        )
        .bind(message_id.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.commit().await?;
            return Ok(false);
        };
        let id: String = row.try_get("id")?;
        let metadata_json: String = row.try_get("metadata_json")?;
        let mut metadata: CalendarMetadata = decode_json(&metadata_json)?;
        if metadata.tzid.is_none() {
            metadata.tzid = tzid.map(str::to_string);
        }
        if all_day {
            metadata.all_day = true;
        }
        metadata.starts_at_utc = starts_at_utc;
        if metadata.ends_at_utc.is_none() {
            metadata.ends_at_utc = ends_at_utc;
        }
        let updated_json = encode_json(&metadata)?;
        let updated_at = Utc::now().timestamp();
        sqlx::query(
            "UPDATE calendar_invites
             SET metadata_json = ?,
                 starts_at_utc = ?,
                 ends_at_utc = ?,
                 tzid = ?,
                 all_day = ?,
                 updated_at = ?
             WHERE id = ?",
        )
        .bind(updated_json)
        .bind(metadata.starts_at_utc.map(|dt| dt.timestamp()))
        .bind(metadata.ends_at_utc.map(|dt| dt.timestamp()))
        .bind(metadata.tzid.as_deref())
        .bind(i64::from(metadata.all_day))
        .bind(updated_at)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub(crate) async fn replace_calendar_invite_for_body(
        &self,
        message_id: &MessageId,
        calendar: Option<&CalendarMetadata>,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        replace_calendar_invite_for_body_tx(&mut tx, message_id, calendar).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Calendar-invite replacement against an open connection. The account
/// lookup runs on that same connection so it sees a message row inserted
/// earlier in the caller's transaction.
pub(crate) async fn replace_calendar_invite_for_body_tx(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
    calendar: Option<&CalendarMetadata>,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM calendar_invites WHERE message_id = ?")
        .bind(message_id.as_str())
        .execute(&mut *conn)
        .await?;

    let Some(calendar) = calendar else {
        return Ok(());
    };

    let account_id: Option<String> =
        sqlx::query_scalar("SELECT account_id FROM messages WHERE id = ?")
            .bind(message_id.as_str())
            .fetch_optional(&mut *conn)
            .await?;
    let Some(account_id) = account_id else {
        return Ok(());
    };

    let id = CalendarInviteId::from_provider_id(
        "calendar",
        &format!(
            "{}:{}:{}:{}:{}",
            account_id,
            message_id,
            calendar.uid.as_deref().unwrap_or(""),
            calendar.recurrence_id.as_deref().unwrap_or(""),
            calendar.method.as_deref().unwrap_or("")
        ),
    );
    let mut normalized = calendar.clone();
    if (normalized.tzid.is_none() || !normalized.all_day) && normalized.starts_at_utc.is_none() {
        if let Some(raw_ics) = normalized.raw_ics.as_deref() {
            let (tzid, all_day) =
                mxr_core::calendar_time::recover_dtstart_params_from_raw_ics(raw_ics);
            if normalized.tzid.is_none() {
                normalized.tzid = tzid;
            }
            if all_day {
                normalized.all_day = true;
            }
        }
    }
    if normalized.starts_at_utc.is_none() {
        normalized.starts_at_utc = mxr_core::calendar_time::calendar_start_utc(&normalized);
    }
    if normalized.ends_at_utc.is_none() {
        normalized.ends_at_utc = mxr_core::calendar_time::calendar_end_utc(&normalized);
    }

    let metadata_json = encode_json(&normalized)?;
    let now = Utc::now().timestamp();
    let organizer_email = normalized
        .organizer
        .as_ref()
        .map(|organizer| organizer.email.clone());
    let current_partstat = normalized
        .attendees
        .iter()
        .find_map(|attendee| attendee.partstat.clone());
    let starts_at_utc = normalized.starts_at_utc.map(|at| at.timestamp());
    let ends_at_utc = normalized.ends_at_utc.map(|at| at.timestamp());

    sqlx::query(
        "INSERT INTO calendar_invites (
             id, account_id, message_id, method, uid, recurrence_id, sequence,
             summary, starts_at, ends_at, starts_at_utc, ends_at_utc, tzid, all_day,
             organizer_email, current_partstat,
             rsvp_requested, metadata_json, raw_ics, created_at, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.as_str())
    .bind(account_id)
    .bind(message_id.as_str())
    .bind(&normalized.method)
    .bind(&normalized.uid)
    .bind(&normalized.recurrence_id)
    .bind(normalized.sequence)
    .bind(&normalized.summary)
    .bind(&normalized.starts_at)
    .bind(&normalized.ends_at)
    .bind(starts_at_utc)
    .bind(ends_at_utc)
    .bind(&normalized.tzid)
    .bind(i64::from(normalized.all_day))
    .bind(organizer_email)
    .bind(current_partstat)
    .bind(normalized.rsvp_requested)
    .bind(metadata_json)
    .bind(&normalized.raw_ics)
    .bind(now)
    .bind(now)
    .execute(&mut *conn)
    .await?;

    Ok(())
}

fn row_to_calendar_invite_record(
    row: sqlx::sqlite::SqliteRow,
) -> Result<CalendarInviteRecord, sqlx::Error> {
    let metadata_json: String = row.try_get("metadata_json")?;
    Ok(CalendarInviteRecord {
        id: decode_id(row.try_get::<&str, _>("id")?)?,
        account_id: decode_id(row.try_get::<&str, _>("account_id")?)?,
        message_id: decode_id(row.try_get::<&str, _>("message_id")?)?,
        metadata: decode_json(&metadata_json)?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use mxr_core::types::{Address, Envelope, MessageBody, MessageFlags};

    async fn insert_invite_msg(
        store: &Store,
        account_id: &AccountId,
        provider_id: &str,
        calendar: CalendarMetadata,
    ) -> MessageId {
        let msg_id = MessageId::from_provider_id("test", provider_id);
        let env = Envelope {
            id: msg_id.clone(),
            account_id: account_id.clone(),
            provider_id: provider_id.to_string(),
            thread_id: mxr_core::id::ThreadId::from_provider_id("test", provider_id),
            message_id_header: None,
            in_reply_to: None,
            references: Vec::new(),
            from: Address {
                name: Some("Alice".into()),
                email: "alice@example.com".into(),
            },
            to: vec![Address {
                name: None,
                email: "user@example.com".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: calendar.summary.clone().unwrap_or_default(),
            date: Utc::now(),
            flags: MessageFlags::empty(),
            snippet: String::new(),
            has_attachments: false,
            size_bytes: 128,
            unsubscribe: mxr_core::types::UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 10,
            label_provider_ids: Vec::new(),
            keywords: std::collections::BTreeSet::new(),
        };
        store.upsert_envelope(&env).await.unwrap();
        let body = MessageBody {
            message_id: msg_id.clone(),
            text_plain: Some("invite".into()),
            text_html: None,
            attachments: Vec::new(),
            fetched_at: Utc::now(),
            metadata: MessageMetadata {
                calendar: Some(calendar),
                ..Default::default()
            },
        };
        store.insert_body(&body).await.unwrap();
        msg_id
    }

    #[tokio::test]
    async fn list_calendar_invites_reconciles_sequences_and_cancels() {
        let store = Store::in_memory().await.unwrap();
        let account = crate::test_fixtures::test_account();
        store.insert_account(&account).await.unwrap();

        let _req0 = insert_invite_msg(
            &store,
            &account.id,
            "m-req0",
            CalendarMetadata {
                method: Some("REQUEST".into()),
                summary: Some("Planning".into()),
                uid: Some("uid-1@example.com".into()),
                sequence: Some(0),
                starts_at: Some("20260601T090000Z".into()),
                ..Default::default()
            },
        )
        .await;

        let req1 = insert_invite_msg(
            &store,
            &account.id,
            "m-req1",
            CalendarMetadata {
                method: Some("REQUEST".into()),
                summary: Some("Planning moved".into()),
                uid: Some("uid-1@example.com".into()),
                sequence: Some(1),
                starts_at: Some("20260602T090000Z".into()),
                ..Default::default()
            },
        )
        .await;

        let list = store
            .list_calendar_invites(20, Some(&account.id))
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].message_id, req1);
        assert!(list[0].metadata.is_update);
        assert!(list[0].metadata.starts_at_utc.is_some());

        let cancel1 = insert_invite_msg(
            &store,
            &account.id,
            "m-cancel1",
            CalendarMetadata {
                method: Some("CANCEL".into()),
                summary: Some("Planning moved".into()),
                uid: Some("uid-1@example.com".into()),
                sequence: Some(1),
                starts_at: Some("20260602T090000Z".into()),
                ..Default::default()
            },
        )
        .await;

        let list_after_cancel = store
            .list_calendar_invites(20, Some(&account.id))
            .await
            .unwrap();
        assert_eq!(list_after_cancel.len(), 1);
        assert_eq!(list_after_cancel[0].message_id, cancel1);
        assert_eq!(
            list_after_cancel[0].metadata.method.as_deref(),
            Some("CANCEL")
        );
    }

    #[tokio::test]
    async fn different_organizer_cannot_supersede_or_cancel_invite() {
        let store = Store::in_memory().await.unwrap();
        let account = crate::test_fixtures::test_account();
        store.insert_account(&account).await.unwrap();

        let original = insert_invite_msg(
            &store,
            &account.id,
            "m-orig",
            CalendarMetadata {
                method: Some("REQUEST".into()),
                summary: Some("Board Review".into()),
                uid: Some("shared-uid@example.com".into()),
                sequence: Some(0),
                organizer: Some(mxr_core::types::CalendarPerson {
                    email: "alice@example.com".into(),
                    name: Some("Alice".into()),
                    uri: None,
                }),
                starts_at: Some("20260601T090000Z".into()),
                ..Default::default()
            },
        )
        .await;

        let spoofed_cancel = insert_invite_msg(
            &store,
            &account.id,
            "m-spoof",
            CalendarMetadata {
                method: Some("CANCEL".into()),
                summary: Some("Board Review".into()),
                uid: Some("shared-uid@example.com".into()),
                sequence: Some(5),
                organizer: Some(mxr_core::types::CalendarPerson {
                    email: "attacker@evil.example".into(),
                    name: None,
                    uri: None,
                }),
                starts_at: Some("20260601T090000Z".into()),
                ..Default::default()
            },
        )
        .await;

        let list = store
            .list_calendar_invites(20, Some(&account.id))
            .await
            .unwrap();
        let ids: Vec<_> = list.iter().map(|r| r.message_id.clone()).collect();
        assert!(ids.contains(&original));
        assert!(ids.contains(&spoofed_cancel));
    }

    #[tokio::test]
    async fn update_calendar_invite_times_preserves_saved_partstat() {
        let store = Store::in_memory().await.unwrap();
        let account = crate::test_fixtures::test_account();
        store.insert_account(&account).await.unwrap();

        let msg_id = insert_invite_msg(
            &store,
            &account.id,
            "m-rsvp-norm",
            CalendarMetadata {
                method: Some("REQUEST".into()),
                summary: Some("Sync".into()),
                uid: Some("sync-uid@example.com".into()),
                starts_at: Some("20260601T090000".into()),
                attendees: vec![mxr_core::types::CalendarAttendee {
                    email: "me@example.com".into(),
                    name: None,
                    uri: None,
                    partstat: Some("NEEDS-ACTION".into()),
                    role: None,
                    rsvp: Some(true),
                }],
                ..Default::default()
            },
        )
        .await;

        sqlx::query("UPDATE calendar_invites SET starts_at_utc = NULL WHERE message_id = ?")
            .bind(msg_id.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        store
            .update_calendar_invite_partstat(&msg_id, "me@example.com", "ACCEPTED")
            .await
            .unwrap();

        let start = chrono::DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = start + chrono::Duration::hours(1);
        let updated = store
            .update_calendar_invite_times(
                &msg_id,
                Some("Europe/London"),
                false,
                Some(start),
                Some(end),
            )
            .await
            .unwrap();
        assert!(updated);

        let record = store
            .get_calendar_invite_for_message(&msg_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.metadata.starts_at_utc, Some(start));
        assert_eq!(record.metadata.tzid.as_deref(), Some("Europe/London"));
        assert_eq!(
            record.metadata.attendees[0].partstat.as_deref(),
            Some("ACCEPTED")
        );
    }
}
