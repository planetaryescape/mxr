use chrono::{DateTime, Utc};
use mxr_core::{CalendarMetadata, MessageFlags, MessageId};

const VIEWER_ATTENDEE: &str = "
    SELECT CASE WHEN COUNT(*) = 1 THEN MIN(attendee.value) END
    FROM json_each(invite.metadata_json, '$.attendees') attendee
    WHERE EXISTS (
        SELECT 1 FROM account_addresses owned
        WHERE owned.account_id = invite.account_id
          AND owned.email = json_extract(attendee.value, '$.email') COLLATE NOCASE
    )";

const ANSWERED: &str = "
    UPPER(COALESCE(json_extract(request.viewer, '$.partstat'), 'NEEDS-ACTION'))
        IN ('ACCEPTED', 'DECLINED', 'TENTATIVE')
    OR EXISTS (
        SELECT 1
        FROM calendar_invites reply
        JOIN messages sent ON sent.id = reply.message_id
        WHERE NULLIF(request.uid, '') IS NOT NULL
          AND NULLIF(request.organizer_email, '') IS NOT NULL
          AND reply.account_id = request.account_id
          AND reply.uid = request.uid
          AND reply.recurrence_id IS request.recurrence_id
          AND COALESCE(reply.sequence, 0) = COALESCE(request.sequence, 0)
          AND reply.organizer_email = request.organizer_email COLLATE NOCASE
          AND UPPER(reply.method) = 'REPLY'
          AND sent.date >= request.message_date
          AND sent.direction = 'outbound'
          AND (sent.flags & ?2) != 0
          AND (sent.flags & ?3) = 0
          AND sent.from_email = json_extract(request.viewer, '$.email') COLLATE NOCASE
          AND EXISTS (
              SELECT 1 FROM json_each(sent.to_addrs) recipient
              WHERE json_extract(recipient.value, '$.email') = request.organizer_email COLLATE NOCASE
          )
          AND json_array_length(reply.metadata_json, '$.attendees') = 1
          AND json_extract(reply.metadata_json, '$.attendees[0].email') = sent.from_email COLLATE NOCASE
          AND UPPER(json_extract(reply.metadata_json, '$.attendees[0].partstat'))
              IN ('ACCEPTED', 'DECLINED', 'TENTATIVE')
    )";

impl super::Store {
    pub async fn invite_awaiting_reply(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<CalendarMetadata>, sqlx::Error> {
        let sql = format!(
            "WITH requests AS MATERIALIZED (
                 SELECT invite.account_id, invite.uid, invite.recurrence_id, invite.sequence,
                        invite.organizer_email, invite.metadata_json, invite.updated_at,
                        source.date AS message_date, ({VIEWER_ATTENDEE}) AS viewer
                 FROM calendar_invites invite
                 JOIN messages source ON source.id = invite.message_id
                 WHERE invite.message_id = ?1
                   AND UPPER(invite.method) = 'REQUEST' AND invite.rsvp_requested = 1
             )
             SELECT metadata_json FROM requests request
             WHERE request.viewer IS NOT NULL
               AND UPPER(COALESCE(json_extract(request.viewer, '$.partstat'), 'NEEDS-ACTION'))
                   = 'NEEDS-ACTION'
               AND NOT ({ANSWERED})
             ORDER BY updated_at DESC LIMIT 1"
        );
        let metadata: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(message_id.as_str())
            .bind(MessageFlags::SENT.bits())
            .bind((MessageFlags::DRAFT | MessageFlags::SPAM).bits())
            .fetch_optional(self.reader())
            .await?;
        metadata.as_deref().map(crate::decode_json).transpose()
    }

    pub async fn complete_answered_rsvp_todos(
        &self,
        now: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        let sql = format!(
            "WITH requests AS MATERIALIZED (
                 SELECT todo.id AS todo_id, invite.account_id, invite.uid, invite.recurrence_id,
                        invite.sequence, invite.organizer_email, source.date AS message_date,
                        ({VIEWER_ATTENDEE}) AS viewer
                 FROM todos todo
                 JOIN calendar_invites invite
                   ON invite.message_id = todo.source_message_id AND invite.account_id = todo.account_id
                 JOIN messages source ON source.id = invite.message_id
                 WHERE todo.kind = 'rsvp' AND todo.state = 'open' AND UPPER(invite.method) = 'REQUEST'
             )
             UPDATE todos SET state = 'done', done_at = ?1, updated_at = ?1
             WHERE id IN (SELECT request.todo_id FROM requests request WHERE {ANSWERED})"
        );
        let result = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(now.timestamp())
            .bind(MessageFlags::SENT.bits())
            .bind((MessageFlags::DRAFT | MessageFlags::SPAM).bits())
            .execute(self.writer())
            .await?;
        Ok(result.rows_affected())
    }
}
