//! Generation-checked, rebuildable thread facts. The daemon owns their shape.
use crate::{encode_json, Store};
use chrono::{DateTime, Utc};
use mxr_core::{AccountId, ThreadId};

/// The two independent inputs a history synopsis observed.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConversationRevision {
    pub thread_id: ThreadId,
    pub input: i64,
    pub view: i64,
}

/// A candidate thread's valid synopsis, or the tokens needed to rebuild it.
pub struct ConversationSummary<T> {
    pub revision: ConversationRevision,
    pub json: Option<T>,
}

/// All source clocks for an account's decoded history facts. View revisions
/// only increase while a thread exists; removing a thread also moves `input`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationHistoryToken {
    input: i64,
    facet: i64,
    view: i64,
    pub next_eligible_at: Option<i64>,
}

/// A synopsis to persist only if its observed inputs have not changed.
#[derive(serde::Serialize)]
pub struct ConversationSummaryWrite {
    pub revision: ConversationRevision,
    pub valid_from: i64,
    pub valid_until: i64,
    pub json: String,
}

impl Store {
    pub async fn conversation_history_token(
        &self,
        account: &AccountId,
        now: DateTime<Utc>,
    ) -> Result<Option<ConversationHistoryToken>, sqlx::Error> {
        let row: Option<(i64, i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT i.revision, f.revision,
             COALESCE((SELECT sum(revision) FROM conversation_view_inputs WHERE account_id = ?1), 0),
             (SELECT min(date) - 86400 FROM messages WHERE account_id = ?1 AND date > ?2)
             FROM accounts a CROSS JOIN assessment_inputs i CROSS JOIN conversation_facet_clock f
             WHERE a.id = ?1 AND i.id = 1 AND f.id = 1"
        ).bind(account.as_str()).bind(now.timestamp() + 86_400).fetch_optional(self.reader()).await?;
        Ok(row.map(
            |(input, facet, view, next_eligible_at)| ConversationHistoryToken {
                input,
                facet,
                view,
                next_eligible_at,
            },
        ))
    }

    async fn conversation_candidates(
        &self,
        account: &AccountId,
        context: &str,
    ) -> Result<String, sqlx::Error> {
        let now = Utc::now().timestamp();
        let (input, facet, cached): (i64, i64, Option<String>) = sqlx::query_as(
            "SELECT i.revision, f.revision, (SELECT s.thread_ids_json FROM conversation_candidate_sets s
             WHERE s.account_id = ?1 AND s.context = ?2 AND s.input_revision = i.revision
                 AND s.facet_revision = f.revision AND s.valid_from <= ?3 AND s.valid_until > ?3)
             FROM assessment_inputs i CROSS JOIN conversation_facet_clock f WHERE i.id = 1 AND f.id = 1"
        ).bind(account.as_str()).bind(context).bind(now).fetch_one(self.reader()).await?;
        if let Some(cached) = cached {
            return Ok(cached);
        }
        let sql = format!(
            "WITH active AS ({}) SELECT json_group_array(thread_id) FROM active",
            crate::desk::CONVERSATION_THREADS
        );
        let ids: String = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(account.as_str())
            .bind(0_i64)
            .bind(0_i64)
            .bind(now + 86_400)
            .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
            .fetch_one(self.reader())
            .await?;
        let next: Option<i64> = sqlx::query_scalar(
            "SELECT min(date) FROM messages WHERE account_id = ?1 AND date > ?2",
        )
        .bind(account.as_str())
        .bind(now + 86_400)
        .fetch_one(self.reader())
        .await?;
        sqlx::query(
            "INSERT INTO conversation_candidate_sets
            SELECT ?1, ?2, i.revision, f.revision, ?5, ?6, ?7
            FROM assessment_inputs i CROSS JOIN conversation_facet_clock f
            WHERE i.id = 1 AND f.id = 1 AND i.revision = ?3 AND f.revision = ?4
                AND EXISTS (SELECT 1 FROM accounts WHERE id = ?1)
            ON CONFLICT(account_id) DO UPDATE SET context = excluded.context,
                input_revision = excluded.input_revision, facet_revision = excluded.facet_revision,
                valid_from = excluded.valid_from, valid_until = excluded.valid_until,
                thread_ids_json = excluded.thread_ids_json",
        )
        .bind(account.as_str())
        .bind(context)
        .bind(input)
        .bind(facet)
        .bind(now)
        .bind(next.map_or(i64::MAX, |date| date - 86_400))
        .bind(&ids)
        .execute(self.writer())
        .await?;
        Ok(ids)
    }

    pub async fn conversation_summaries<T: serde::de::DeserializeOwned>(
        &self,
        account: &AccountId,
        context: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<ConversationSummary<T>>, sqlx::Error> {
        use futures::TryStreamExt;
        use sqlx::Row;

        let started = std::time::Instant::now();
        let candidates = self.conversation_candidates(account, context).await?;
        let sql = "WITH active AS (SELECT value AS thread_id FROM json_each(?3)),
             revisions AS MATERIALIZED (
                 SELECT i.thread_id, i.effective_revision FROM active
                 CROSS JOIN assessment_effective_thread_inputs i
                     ON i.account_id = ?1 AND i.thread_id = active.thread_id
             )
             SELECT i.thread_id, i.effective_revision, COALESCE(v.revision, 0),
                 CASE WHEN s.input_revision = i.effective_revision AND s.view_revision = COALESCE(v.revision, 0)
                     AND s.context = ?2 AND s.valid_from <= ?4 AND s.valid_until > ?4 THEN s.summary_json END
             FROM revisions i
             LEFT JOIN conversation_view_inputs v ON v.account_id = ?1 AND v.thread_id = i.thread_id
             LEFT JOIN conversation_summaries s ON s.account_id = ?1 AND s.thread_id = i.thread_id";
        let mut rows_stream = sqlx::query(sql)
            .bind(account.as_str())
            .bind(context)
            .bind(candidates)
            .bind(now.timestamp())
            .fetch(self.reader());
        let mut summaries = Vec::new();
        while let Some(row) = rows_stream.try_next().await? {
            let thread_id: String = row.try_get(0)?;
            let thread_id: ThreadId = crate::decode_id(&thread_id)?;
            let input: i64 = row.try_get(1)?;
            let view: i64 = row.try_get(2)?;
            let summary_json: Option<String> = row.try_get(3)?;
            let json: Option<T> = match summary_json {
                Some(raw) => crate::decode_json(&raw)?,
                None => None,
            };
            summaries.push(ConversationSummary {
                revision: ConversationRevision {
                    thread_id,
                    input,
                    view,
                },
                json,
            });
        }
        crate::trace_query("messages.conversation_summaries", started, summaries.len());
        Ok(summaries)
    }

    pub async fn save_conversation_summaries(
        &self,
        account: &AccountId,
        context: &str,
        summaries: &[ConversationSummaryWrite],
    ) -> Result<(), sqlx::Error> {
        if summaries.is_empty() {
            return Ok(());
        }
        let mut tx = self.writer().begin().await?;
        for chunk in summaries.chunks(250) {
            sqlx::query("INSERT INTO conversation_summaries
                SELECT ?1, i.thread_id, i.effective_revision, COALESCE(v.revision, 0), ?2,
                    json_extract(w.value, '$.valid_from'), json_extract(w.value, '$.valid_until'), json_extract(w.value, '$.json')
                FROM json_each(?3) w CROSS JOIN assessment_effective_thread_inputs i
                    ON i.account_id = ?1 AND i.thread_id = json_extract(w.value, '$.revision.thread_id')
                LEFT JOIN conversation_view_inputs v ON v.account_id = ?1 AND v.thread_id = i.thread_id
                WHERE i.effective_revision = json_extract(w.value, '$.revision.input')
                    AND COALESCE(v.revision, 0) = json_extract(w.value, '$.revision.view')
                ON CONFLICT(account_id, thread_id) DO UPDATE SET input_revision = excluded.input_revision,
                    view_revision = excluded.view_revision, context = excluded.context,
                    valid_from = excluded.valid_from, valid_until = excluded.valid_until, summary_json = excluded.summary_json")
                .bind(account.as_str()).bind(context).bind(encode_json(&chunk)?)
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use mxr_core::{MessageDirection, MessageFlags};

    #[tokio::test]
    async fn deleting_one_source_clears_the_whole_synopsis_and_rejects_its_late_writer() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let first = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        let mut second = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        second.thread_id = first.thread_id.clone();
        second.provider_id = format!("fake-{}", second.id);
        second.message_id_header = Some(format!("<{}@example.test>", second.id));
        for mail in [&first, &second] {
            store
                .upsert_envelope_with_direction(mail, MessageDirection::Outbound)
                .await
                .unwrap();
        }
        let now = Utc::now();
        let before = snapshot(&store, &account.id, now).await.revision;
        save(&store, &account.id, before.clone(), now).await;
        sqlx::query("DELETE FROM messages WHERE id = ?")
            .bind(first.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();
        let retained: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_summaries")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(
            retained, 0,
            "even a partial thread delete erases derived text"
        );
        let sets: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_candidate_sets")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(sets, 0);
        save(&store, &account.id, before, now).await;
        assert!(snapshot(&store, &account.id, now).await.json.is_none());
    }

    #[tokio::test]
    async fn candidate_sets_never_freeze_previously_excluded_threads() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
            .await
            .unwrap();
        sqlx::query("INSERT INTO mail_assessments SELECT ?1, ?2, ?3, 'fixture', effective_revision, '{\"home\":\"updates\"}' FROM assessment_effective_thread_inputs WHERE account_id = ?2 AND thread_id = ?4")
            .bind(mail.id.as_str()).bind(account.id.as_str())
            .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION).bind(mail.thread_id.as_str())
            .execute(store.writer()).await.unwrap();
        let now = Utc::now();
        for _ in 0..2 {
            assert!(store
                .conversation_summaries::<String>(&account.id, "test-context", now)
                .await
                .unwrap()
                .is_empty());
        }
        sqlx::query("UPDATE mail_assessments SET assessment_json = '{\"home\":\"messages\"}' WHERE message_id = ?")
            .bind(mail.id.as_str()).execute(store.writer()).await.unwrap();
        assert_eq!(
            snapshot(&store, &account.id, now).await.revision.thread_id,
            mail.thread_id
        );
        sqlx::query("UPDATE mail_assessments SET assessment_json = '{\"home\":\"updates\"}' WHERE message_id = ?")
            .bind(mail.id.as_str()).execute(store.writer()).await.unwrap();
        assert!(store
            .conversation_summaries::<String>(&account.id, "test-context", now)
            .await
            .unwrap()
            .is_empty());
        sqlx::query("DELETE FROM mail_assessments WHERE message_id = ?")
            .bind(mail.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();
        assert_eq!(
            snapshot(&store, &account.id, now).await.revision.thread_id,
            mail.thread_id
        );
    }

    async fn snapshot(
        store: &Store,
        account: &AccountId,
        now: DateTime<Utc>,
    ) -> ConversationSummary<String> {
        let mut rows = store
            .conversation_summaries::<String>(account, "test-context", now)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }

    async fn save(
        store: &Store,
        account: &AccountId,
        revision: ConversationRevision,
        now: DateTime<Utc>,
    ) {
        store
            .save_conversation_summaries(
                account,
                "test-context",
                &[ConversationSummaryWrite {
                    revision,
                    valid_from: now.timestamp(),
                    valid_until: now.timestamp() + 100,
                    json: encode_json(&"synthetic thread facts").unwrap(),
                }],
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn summaries_validate_context_clock_account_and_both_input_tokens() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Outbound)
            .await
            .unwrap();
        let now = Utc::now();
        let first = snapshot(&store, &account.id, now).await;
        assert!(first.json.is_none());
        save(&store, &account.id, first.revision.clone(), now).await;
        assert_eq!(
            snapshot(&store, &account.id, now).await.json.as_deref(),
            Some("synthetic thread facts")
        );
        assert!(store
            .conversation_summaries::<String>(&account.id, "other-context", now)
            .await
            .unwrap()[0]
            .json
            .is_none());
        assert!(
            snapshot(&store, &account.id, now - chrono::Duration::seconds(1))
                .await
                .json
                .is_none()
        );
        assert!(
            snapshot(&store, &account.id, now + chrono::Duration::seconds(100))
                .await
                .json
                .is_none()
        );
        assert!(store
            .conversation_summaries::<String>(&AccountId::new(), "test-context", now)
            .await
            .unwrap()
            .is_empty());

        mail.flags |= MessageFlags::READ;
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Outbound)
            .await
            .unwrap();
        let read = snapshot(&store, &account.id, now).await;
        assert!(read.json.is_none());
        assert_eq!(
            first.revision.input, read.revision.input,
            "read flags are not classifier inputs"
        );
        assert!(read.revision.view > first.revision.view);
        save(&store, &account.id, first.revision, now).await;
        assert!(snapshot(&store, &account.id, now).await.json.is_none());
        save(&store, &account.id, read.revision, now).await;
        assert!(snapshot(&store, &account.id, now).await.json.is_some());

        mail.subject.push_str(" changed");
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Outbound)
            .await
            .unwrap();
        assert!(snapshot(&store, &account.id, now).await.json.is_none());
    }

    #[tokio::test]
    async fn stored_json_null_decodes_as_absent_summary_and_large_batches_commit() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Outbound)
            .await
            .unwrap();
        let now = Utc::now();
        let first = snapshot(&store, &account.id, now).await;
        store
            .save_conversation_summaries(
                &account.id,
                "test-context",
                &[ConversationSummaryWrite {
                    revision: first.revision,
                    valid_from: now.timestamp(),
                    valid_until: now.timestamp() + 100,
                    json: "null".to_string(),
                }],
            )
            .await
            .unwrap();
        assert!(snapshot(&store, &account.id, now).await.json.is_none());

        let mut writes = Vec::new();
        for i in 0..260 {
            let mut env = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            env.provider_id = format!("batch-{i}");
            env.message_id_header = Some(format!("<batch-{i}@example.test>"));
            store
                .upsert_envelope_with_direction(&env, MessageDirection::Outbound)
                .await
                .unwrap();
        }
        let rows = store
            .conversation_summaries::<String>(&account.id, "test-context", now)
            .await
            .unwrap();
        assert_eq!(rows.len(), 261);
        for row in rows {
            writes.push(ConversationSummaryWrite {
                revision: row.revision,
                valid_from: now.timestamp(),
                valid_until: now.timestamp() + 100,
                json: encode_json(&"batch-summary").unwrap(),
            });
        }
        store
            .save_conversation_summaries(&account.id, "test-context", &writes)
            .await
            .unwrap();
        let persisted = store
            .conversation_summaries::<String>(&account.id, "test-context", now)
            .await
            .unwrap();
        assert_eq!(persisted.len(), 261);
        assert!(persisted
            .iter()
            .all(|row| row.json.as_deref() == Some("batch-summary")));
    }
}
