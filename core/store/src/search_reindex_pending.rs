//! Messages whose lexical search entry may be stale, waiting for a reindex.
//!
//! Unchecked queries, like the other internal maintenance queries, so the
//! table needs no `.sqlx` cache entry.

use crate::{decode_id, encode_json};
use mxr_core::id::MessageId;
use sqlx::AssertSqlSafe;

/// One message waiting for a search reindex. `marked_at` goes up each time the
/// message is marked again, so clearing a mark that was read earlier never
/// clears a change made since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReindexMark {
    pub message_id: MessageId,
    pub marked_at: i64,
}

pub(crate) const REMARK_SQL: &str = "ON CONFLICT(message_id) DO UPDATE SET
     marked_at = MAX(excluded.marked_at, search_reindex_pending.marked_at + 1)";

pub(crate) fn mark_time() -> i64 {
    chrono::Utc::now().timestamp_micros()
}

pub(crate) async fn mark_reindex_on(
    conn: &mut sqlx::SqliteConnection,
    message_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "INSERT INTO search_reindex_pending (message_id, marked_at) VALUES (?, ?)
         {REMARK_SQL} RETURNING marked_at"
    )))
    .bind(message_id)
    .bind(mark_time())
    .fetch_one(conn)
    .await
}

fn decode_marks(rows: Vec<(String, i64)>) -> Result<Vec<ReindexMark>, sqlx::Error> {
    rows.into_iter()
        .map(|(message_id, marked_at)| {
            Ok(ReindexMark {
                message_id: decode_id(&message_id)?,
                marked_at,
            })
        })
        .collect()
}

impl super::Store {
    /// Marks `message_ids` for the next search reindex and returns the marks.
    pub async fn mark_search_reindex_pending(
        &self,
        message_ids: &[MessageId],
    ) -> Result<Vec<ReindexMark>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut marks = Vec::with_capacity(message_ids.len());
        let mut tx = self.writer().begin().await?;
        for message_id in message_ids {
            marks.push(ReindexMark {
                message_id: message_id.clone(),
                marked_at: mark_reindex_on(&mut tx, &message_id.as_str()).await?,
            });
        }
        tx.commit().await?;
        Ok(marks)
    }

    /// Up to `limit` marks, oldest first.
    pub async fn list_search_reindex_pending(
        &self,
        limit: u32,
    ) -> Result<Vec<ReindexMark>, sqlx::Error> {
        decode_marks(
            sqlx::query_as(
                "SELECT message_id, marked_at FROM search_reindex_pending
                 ORDER BY marked_at ASC, message_id ASC LIMIT ?",
            )
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?,
        )
    }

    /// The marks these messages have now. Read them before reading the
    /// messages for the index, and clear exactly these afterwards.
    pub async fn search_reindex_marks(
        &self,
        message_ids: &[MessageId],
    ) -> Result<Vec<ReindexMark>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = message_ids.iter().map(MessageId::as_str).collect();
        decode_marks(
            sqlx::query_as(
                "SELECT message_id, marked_at FROM search_reindex_pending
                 WHERE message_id IN (SELECT value FROM json_each(?))",
            )
            .bind(encode_json(&ids)?)
            .fetch_all(self.reader())
            .await?,
        )
    }

    /// Clears these marks. A message marked again since keeps its newer mark.
    pub async fn clear_search_reindex_pending(
        &self,
        marks: &[ReindexMark],
    ) -> Result<(), sqlx::Error> {
        if marks.is_empty() {
            return Ok(());
        }
        let mut tx = self.writer().begin().await?;
        for mark in marks {
            sqlx::query(
                "DELETE FROM search_reindex_pending WHERE message_id = ? AND marked_at = ?",
            )
            .bind(mark.message_id.as_str())
            .bind(mark.marked_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    #[tokio::test]
    async fn a_change_made_while_search_reads_the_message_stays_marked() {
        let store = Store::in_memory().await.unwrap();
        let id = MessageId::new();
        store
            .mark_search_reindex_pending(std::slice::from_ref(&id))
            .await
            .unwrap();
        let read = store.list_search_reindex_pending(10).await.unwrap();

        store
            .mark_search_reindex_pending(std::slice::from_ref(&id))
            .await
            .unwrap();
        store.clear_search_reindex_pending(&read).await.unwrap();

        let left = store.list_search_reindex_pending(10).await.unwrap();
        assert_eq!(left.len(), 1, "the second change is not indexed yet");
        store.clear_search_reindex_pending(&left).await.unwrap();
        assert!(store
            .list_search_reindex_pending(10)
            .await
            .unwrap()
            .is_empty());
    }
}
