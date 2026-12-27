use crate::{decode_id, decode_timestamp, trace_query};
use chrono::{DateTime, Utc};
use mxr_core::id::*;
use mxr_core::types::*;
use sqlx::{QueryBuilder, Row, Sqlite};
use std::collections::HashMap;
use std::time::Instant;

/// `e` is an event for inbox label `l`. The last observed transition wins,
/// using event ids to distinguish archive/undo in the same second.
pub(crate) const EXTERNAL_FILING: &str = "e.event_type IN ('unlabeled', 'archived')
    AND e.source = 'sync'
    AND NOT EXISTS (
        SELECT 1 FROM message_events newer
        WHERE newer.message_id=e.message_id AND newer.label_id=e.label_id
          AND newer.id>e.id
          AND newer.event_type IN ('labeled','unlabeled','archived','unarchived')
    )
    AND NOT EXISTS (
        SELECT 1 FROM message_labels ml
        WHERE ml.message_id=e.message_id AND ml.label_id=l.id
    )";

pub(crate) async fn insert_message_event_on(
    conn: &mut sqlx::SqliteConnection,
    event: &MessageEvent,
) -> Result<(), sqlx::Error> {
    let message_id = event.message_id.as_str();
    let account_id = event.account_id.as_str();
    let event_type = event.event_type.as_db_str();
    let source = event.source.as_db_str();
    let label_id = event.label_id.as_ref().map(|l| l.as_str().clone());
    let occurred_at = event.occurred_at;
    let metadata_json = event.metadata_json.as_deref();
    sqlx::query!(
        r#"
            INSERT INTO message_events (
                message_id, account_id, event_type, source,
                label_id, occurred_at, metadata_json
            ) VALUES (?, ?, ?, ?, ?, ?, ?)
            "#,
        message_id,
        account_id,
        event_type,
        source,
        label_id,
        occurred_at,
        metadata_json,
    )
    .execute(conn)
    .await?;
    Ok(())
}

impl super::Store {
    /// Append a state-transition event for a message. Callers must have
    /// already detected a real transition; this method writes unconditionally.
    pub async fn insert_message_event(&self, event: &MessageEvent) -> Result<(), sqlx::Error> {
        let mut conn = self.writer().acquire().await?;
        insert_message_event_on(&mut conn, event).await
    }

    /// List all events for a message, ordered by occurrence ascending.
    pub async fn list_message_events(
        &self,
        message_id: &MessageId,
    ) -> Result<Vec<MessageEvent>, sqlx::Error> {
        let started_at = Instant::now();
        let mid = message_id.as_str();
        let rows = sqlx::query!(
            r#"
            SELECT
                message_id  as "message_id!",
                account_id  as "account_id!",
                event_type  as "event_type!",
                source      as "source!",
                label_id,
                occurred_at as "occurred_at!: i64",
                metadata_json
            FROM message_events
            WHERE message_id = ?
            ORDER BY occurred_at ASC, id ASC
            "#,
            mid,
        )
        .fetch_all(self.reader())
        .await?;
        trace_query("message_events.list_for_message", started_at, rows.len());

        let mut events = Vec::with_capacity(rows.len());
        for r in rows {
            let event_type = MessageEventType::from_db_str(&r.event_type).ok_or_else(|| {
                sqlx::Error::Decode(
                    format!("unknown message_events.event_type: {}", r.event_type).into(),
                )
            })?;
            let source = EventSource::from_db_str(&r.source).ok_or_else(|| {
                sqlx::Error::Decode(format!("unknown message_events.source: {}", r.source).into())
            })?;
            events.push(MessageEvent {
                message_id: decode_id(&r.message_id)?,
                account_id: decode_id(&r.account_id)?,
                event_type,
                source,
                label_id: r.label_id.as_deref().map(decode_id).transpose()?,
                occurred_at: r.occurred_at,
                metadata_json: r.metadata_json,
            });
        }
        Ok(events)
    }

    /// The messages whose inbox label was last removed by a provider sync and
    /// that are still out of the inbox.
    ///
    /// This is the evidence behind "left the inbox". A local archive or
    /// return to inbox supersedes the outside signal, even in the same second.
    pub async fn externally_filed_messages(
        &self,
        account_id: Option<&AccountId>,
        message_ids: &[MessageId],
    ) -> Result<HashMap<MessageId, DateTime<Utc>>, sqlx::Error> {
        let started_at = Instant::now();
        let mut filed = HashMap::new();
        for chunk in message_ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let mut qb = QueryBuilder::<Sqlite>::new(
                r#"SELECT e.message_id, MAX(e.occurred_at) AS filed_at
                     FROM message_events e
                     JOIN labels l ON l.id = e.label_id
                    WHERE ("#,
            );
            qb.push_bind(account_id.map(AccountId::as_str));
            qb.push(" IS NULL OR e.account_id = ");
            qb.push_bind(account_id.map(AccountId::as_str));
            qb.push(") AND UPPER(l.provider_id) = 'INBOX' AND ");
            qb.push(EXTERNAL_FILING);
            qb.push(" AND e.message_id IN (");
            let mut ids = qb.separated(", ");
            for id in chunk {
                ids.push_bind(id.as_str().clone());
            }
            qb.push(") GROUP BY e.message_id");
            for row in qb.build().fetch_all(self.reader()).await? {
                filed.insert(
                    decode_id(&row.get::<String, _>(0))?,
                    decode_timestamp(row.try_get("filed_at")?)?,
                );
            }
        }
        trace_query("message_events.externally_filed", started_at, filed.len());
        Ok(filed)
    }
}
