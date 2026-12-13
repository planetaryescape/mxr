use crate::{decode_id, decode_json, decode_timestamp, trace_query};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use sqlx::Row;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadingRow {
    pub id: MessageId,
    pub thread_id: ThreadId,
    pub message_id_header: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub subject: String,
    pub date: chrono::DateTime<chrono::Utc>,
}

impl super::Store {
    pub async fn list_threading_rows_by_account(
        &self,
        account_id: &AccountId,
        limit: u32,
    ) -> Result<Vec<ThreadingRow>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(
            "SELECT id, thread_id, message_id_header, in_reply_to, reference_headers, subject, date
             FROM messages
             WHERE account_id = ?
             ORDER BY sort_date DESC, id DESC
             LIMIT ?",
        )
        .bind(account_id.as_str())
        .bind(i64::from(limit))
        .try_map(|row| decode_threading_row(&row))
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "message.list_threading_rows_by_account",
            started_at,
            rows.len(),
        );
        Ok(rows)
    }
}

fn decode_threading_row(row: &sqlx::sqlite::SqliteRow) -> Result<ThreadingRow, sqlx::Error> {
    Ok(ThreadingRow {
        id: decode_id(row.try_get("id")?)?,
        thread_id: decode_id(row.try_get("thread_id")?)?,
        message_id_header: row.try_get("message_id_header")?,
        in_reply_to: row.try_get("in_reply_to")?,
        references: row
            .try_get::<Option<&str>, _>("reference_headers")?
            .map(decode_json)
            .transpose()?
            .unwrap_or_default(),
        subject: row.try_get("subject")?,
        date: decode_timestamp(row.try_get("date")?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use mxr_core::types::Envelope;

    fn projected(envelope: Envelope) -> ThreadingRow {
        ThreadingRow {
            id: envelope.id,
            thread_id: envelope.thread_id,
            message_id_header: envelope.message_id_header,
            in_reply_to: envelope.in_reply_to,
            references: envelope.references,
            subject: envelope.subject,
            date: envelope.date,
        }
    }

    async fn store_envelope(
        store: &Store,
        account_id: &AccountId,
        provider_id: &str,
        edit: impl FnOnce(&mut Envelope),
    ) -> MessageId {
        let mut envelope = TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .build();
        envelope.provider_id = provider_id.into();
        envelope.message_id_header = Some(format!("<{provider_id}@example.com>"));
        edit(&mut envelope);
        store.upsert_envelope(&envelope).await.unwrap()
    }

    #[tokio::test]
    async fn threading_rows_match_the_envelope_list_in_order_window_and_fields() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        let mut other = test_account();
        other.email = "other@example.com".into();
        store.insert_account(&account).await.unwrap();
        store.insert_account(&other).await.unwrap();
        let now = chrono::Utc::now();
        let tied = now - chrono::Duration::hours(1);

        for index in 0..4 {
            store_envelope(&store, &account.id, &format!("tied-{index}"), |envelope| {
                envelope.date = tied;
            })
            .await;
        }
        let reply = store_envelope(&store, &account.id, "reply", |envelope| {
            envelope.date = now - chrono::Duration::minutes(1);
            envelope.in_reply_to = Some("<tied-1@example.com>".into());
            envelope.references = vec!["<gone@example.com>".into(), "<tied-1@example.com>".into()];
            envelope.subject = "Re: Grüße".into();
        })
        .await;
        let headerless = store_envelope(&store, &account.id, "headerless", |envelope| {
            envelope.date = now - chrono::Duration::hours(2);
            envelope.message_id_header = None;
            envelope.subject = String::new();
        })
        .await;
        let future = store_envelope(&store, &account.id, "future", |envelope| {
            envelope.date = now + chrono::Duration::days(30);
        })
        .await;
        let foreign = store_envelope(&store, &other.id, "foreign", |envelope| {
            envelope.date = now;
        })
        .await;
        sqlx::query("UPDATE messages SET reference_headers = NULL WHERE id = ?")
            .bind(headerless.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        let rows = store
            .list_threading_rows_by_account(&account.id, 100)
            .await
            .unwrap();
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0].id, reply);
        assert_eq!(rows[5].id, headerless);
        assert_eq!(rows[6].id, future);
        assert!(rows[1..5].windows(2).all(|pair| {
            pair[0].date == pair[1].date && pair[0].id.as_str() > pair[1].id.as_str()
        }));
        assert!(rows.iter().all(|row| row.id != foreign));

        for limit in [0, 3, 100] {
            let expected: Vec<ThreadingRow> = store
                .list_envelopes_by_account(&account.id, limit, 0)
                .await
                .unwrap()
                .into_iter()
                .map(projected)
                .collect();
            let rows = store
                .list_threading_rows_by_account(&account.id, limit)
                .await
                .unwrap();
            assert_eq!(rows, expected, "limit {limit}");
        }
    }

    #[tokio::test]
    async fn malformed_reference_headers_fail_the_read() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let id = store_envelope(&store, &account.id, "broken", |_| {}).await;
        sqlx::query("UPDATE messages SET reference_headers = 'not json' WHERE id = ?")
            .bind(id.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        let error = store
            .list_threading_rows_by_account(&account.id, 100)
            .await
            .unwrap_err();

        assert!(matches!(error, sqlx::Error::Decode(_)), "{error:?}");
    }
}
