//! Per-mode done marks (`mode_done`): Messages, Notices and Newsletters each
//! keep their own "done here" watermark per thread, read like
//! `DeskDismissal`, so done in one mode never clears another and a message
//! stored after the mark brings the thread back to that mode only.
//!
//! The caller reads the watermark from the messages it planned from and
//! writes exactly that, as the desk's Done does: a message stored between
//! plan and write stays uncovered.

use chrono::Utc;
use mxr_core::id::{AccountId, ThreadId};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::HashMap;

use crate::desk::dismissal_from_row;
use crate::{decode_id, DeskDismissal, DeskDismissalRow, UndoEntrySnapshot};

/// Done in `mode` through the messages stored so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeDoneMark {
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    /// `messages`, `updates` or `reading`.
    pub mode: String,
    pub through: DeskDismissal,
}

/// A thread's mark in one mode before a write, so undo can put it back
/// exactly: `None` means it had none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeDonePrior {
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<DeskDismissalRow>,
}

async fn upsert_mark(
    tx: &mut sqlx::SqliteConnection,
    account_id: &AccountId,
    thread_id: &ThreadId,
    mode: &str,
    row: DeskDismissalRow,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mode_done
             (account_id, thread_id, mode, through_rowid, through_date, through_message_id,
              through_count, done_at, covered_ids)
         VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(account_id, thread_id, mode) DO UPDATE SET
             covered_ids = excluded.covered_ids,
             through_date = excluded.through_date,
             through_message_id = excluded.through_message_id,
             through_count = excluded.through_count,
             done_at = excluded.done_at",
    )
    .bind(account_id.as_str())
    .bind(thread_id.as_str())
    .bind(mode)
    .bind(row.through_date)
    .bind(row.through_message_id.to_string())
    .bind(row.through_count)
    .bind(row.dismissed_at)
    .bind(crate::desk_done::covered_json(&row)?)
    .execute(tx)
    .await?;
    Ok(())
}

pub(crate) async fn upsert_marks_on(
    conn: &mut sqlx::SqliteConnection,
    marks: &[ModeDoneMark],
    now: chrono::DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    for mark in marks {
        let row = DeskDismissalRow::new(&mark.through, now.timestamp());
        upsert_mark(conn, &mark.account_id, &mark.thread_id, &mark.mode, row).await?;
    }
    Ok(())
}

pub(crate) async fn mark_before_on(
    conn: &mut sqlx::SqliteConnection,
    account_id: &AccountId,
    thread_id: &ThreadId,
    mode: &str,
) -> Result<ModeDonePrior, sqlx::Error> {
    let row = sqlx::query(
        "SELECT through_date, through_message_id, through_count, done_at, covered_ids
         FROM mode_done
         WHERE account_id = ?1 AND thread_id = ?2 AND mode = ?3",
    )
    .bind(account_id.as_str())
    .bind(thread_id.as_str())
    .bind(mode)
    .fetch_optional(conn)
    .await?;
    Ok(ModeDonePrior {
        account_id: account_id.clone(),
        thread_id: thread_id.clone(),
        mode: mode.to_string(),
        prior: row
            .map(|row| DeskDismissalRow::from_row(&row, "done_at"))
            .transpose()?,
    })
}

pub(crate) async fn put_back_marks_on(
    conn: &mut sqlx::SqliteConnection,
    priors: &[ModeDonePrior],
) -> Result<(), sqlx::Error> {
    for entry in priors {
        match &entry.prior {
            Some(row) => {
                upsert_mark(
                    conn,
                    &entry.account_id,
                    &entry.thread_id,
                    &entry.mode,
                    row.clone(),
                )
                .await?;
            }
            None => {
                sqlx::query(
                    "DELETE FROM mode_done
                     WHERE account_id = ?1 AND thread_id = ?2 AND mode = ?3",
                )
                .bind(entry.account_id.as_str())
                .bind(entry.thread_id.as_str())
                .bind(&entry.mode)
                .execute(&mut *conn)
                .await?;
            }
        }
    }
    Ok(())
}

pub(crate) async fn lower_marks_on(
    conn: &mut sqlx::SqliteConnection,
    priors: &[ModeDonePrior],
) -> Result<(), sqlx::Error> {
    let reach = |mark: &DeskDismissalRow| (mark.through_date, mark.through_count);
    for entry in priors {
        let now = mark_before_on(conn, &entry.account_id, &entry.thread_id, &entry.mode)
            .await?
            .prior;
        if now.as_ref().map(reach) > entry.prior.as_ref().map(reach) {
            put_back_marks_on(conn, std::slice::from_ref(entry)).await?;
        }
    }
    Ok(())
}

impl super::Store {
    /// Every thread marked done in `mode` in this account.
    pub async fn mode_done_marks(
        &self,
        account_id: &AccountId,
        mode: &str,
    ) -> Result<HashMap<ThreadId, DeskDismissal>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT thread_id, through_date, through_message_id, through_count, covered_ids
             FROM mode_done WHERE account_id = ?1 AND mode = ?2",
        )
        .bind(account_id.as_str())
        .bind(mode)
        .fetch_all(self.reader())
        .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    decode_id(row.try_get::<&str, _>("thread_id")?)?,
                    dismissal_from_row(row)?,
                ))
            })
            .collect()
    }

    /// Every mode's mark on these threads, keyed by thread and mode.
    pub async fn mode_done_for_threads(
        &self,
        account_id: &AccountId,
        thread_ids: &[ThreadId],
    ) -> Result<HashMap<(ThreadId, String), DeskDismissal>, sqlx::Error> {
        if thread_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let wanted =
            serde_json::to_string(&thread_ids.iter().map(ThreadId::as_str).collect::<Vec<_>>())
                .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query(
            "SELECT thread_id, mode, through_date, through_message_id, through_count, covered_ids
             FROM mode_done
             WHERE account_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))",
        )
        .bind(account_id.as_str())
        .bind(wanted)
        .fetch_all(self.reader())
        .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    (
                        decode_id(row.try_get::<&str, _>("thread_id")?)?,
                        row.try_get::<String, _>("mode")?,
                    ),
                    dismissal_from_row(row)?,
                ))
            })
            .collect()
    }

    /// The marks these threads have now in each named mode, one entry per
    /// key asked for (`prior: None` when there is none).
    pub async fn mode_done_priors(
        &self,
        keys: &[(AccountId, ThreadId, String)],
    ) -> Result<Vec<ModeDonePrior>, sqlx::Error> {
        let mut priors = Vec::with_capacity(keys.len());
        let mut conn = self.reader().acquire().await?;
        for (account_id, thread_id, mode) in keys {
            priors.push(mark_before_on(&mut conn, account_id, thread_id, mode).await?);
        }
        Ok(priors)
    }

    /// Mark threads done in their modes through the given watermarks.
    pub async fn mark_mode_done(&self, marks: &[ModeDoneMark]) -> Result<(), sqlx::Error> {
        if marks.is_empty() {
            return Ok(());
        }
        let mut tx = self.writer().begin().await?;
        upsert_marks_on(&mut tx, marks, Utc::now()).await?;
        tx.commit().await
    }

    /// Clear threads' marks in one mode, wherever they are. Returns how
    /// many were cleared.
    pub async fn clear_mode_done(
        &self,
        thread_ids: &[ThreadId],
        mode: &str,
    ) -> Result<u64, sqlx::Error> {
        if thread_ids.is_empty() {
            return Ok(0);
        }
        let wanted =
            serde_json::to_string(&thread_ids.iter().map(ThreadId::as_str).collect::<Vec<_>>())
                .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let result = sqlx::query(
            "DELETE FROM mode_done
             WHERE mode = ?2 AND thread_id IN (SELECT value FROM json_each(?1))",
        )
        .bind(wanted)
        .bind(mode)
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn lift_done_marks_for_inbox_again(
        &self,
        snapshots: &[UndoEntrySnapshot],
        given_since: i64,
    ) -> Result<u64, sqlx::Error> {
        if snapshots.is_empty() {
            return Ok(0);
        }
        let result = sqlx::query(
            "DELETE FROM mode_done
             WHERE done_at >= ?2 AND (account_id, thread_id) IN (
                 SELECT m.account_id, m.thread_id
                 FROM json_each(?1) snapshot
                 JOIN messages m ON m.id = json_extract(snapshot.value, '$.message_id')
                 JOIN labels l ON l.account_id = m.account_id
                   AND (l.role = 'inbox' OR l.provider_id = 'INBOX' COLLATE NOCASE)
                 WHERE l.provider_id IN (
                     SELECT value
                     FROM json_each(snapshot.value, '$.prior_label_provider_ids')))",
        )
        .bind(crate::encode_json(&snapshots)?)
        .bind(given_since)
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    /// Put marks back as they were: the prior row, or none.
    pub async fn put_back_mode_done(&self, priors: &[ModeDonePrior]) -> Result<(), sqlx::Error> {
        if priors.is_empty() {
            return Ok(());
        }
        let mut tx = self.writer().begin().await?;
        put_back_marks_on(&mut tx, priors).await?;
        tx.commit().await
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::*;
    use crate::Store;
    use mxr_core::id::ThreadId;

    use super::*;

    #[tokio::test]
    async fn an_undo_that_brings_mail_back_to_the_inbox_lifts_only_a_later_done() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        store
            .upsert_label(&mxr_core::types::Label {
                id: mxr_core::LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
                account_id: account.id.clone(),
                name: "Inbox".into(),
                kind: mxr_core::types::LabelKind::System,
                color: None,
                provider_id: "INBOX".into(),
                unread_count: 0,
                total_count: 0,
                role: None,
            })
            .await
            .unwrap();
        for (prior, undone_change_was_at, lifted) in [
            (vec!["INBOX".to_string()], -60, 1),
            (vec!["INBOX".to_string()], 60, 0),
            (vec!["Work".to_string()], -60, 0),
        ] {
            let envelope = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            store.upsert_envelope(&envelope).await.unwrap();
            store
                .mark_mode_done(&[ModeDoneMark {
                    account_id: account.id.clone(),
                    thread_id: envelope.thread_id.clone(),
                    mode: "messages".into(),
                    through: DeskDismissal {
                        through_date: 1,
                        through_id: *envelope.id.as_uuid(),
                        through_count: 1,
                        covered: None,
                    },
                }])
                .await
                .unwrap();
            let snapshot = UndoEntrySnapshot {
                message_id: envelope.id.clone(),
                account_id: account.id.clone(),
                provider_id: envelope.provider_id.clone(),
                prior_flags_bits: 0,
                prior_label_provider_ids: prior,
                uncertain: false,
                flags_named_as_labels: 0,
                waiting: None,
            };
            let since = Utc::now().timestamp() + undone_change_was_at;
            assert_eq!(
                store
                    .lift_done_marks_for_inbox_again(&[snapshot], since)
                    .await
                    .unwrap(),
                lifted
            );
        }
    }

    #[tokio::test]
    async fn marks_are_per_mode_and_undo_puts_them_back() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let thread = ThreadId::new();
        let newest = uuid::Uuid::now_v7();
        let mark = |mode: &str, date| ModeDoneMark {
            account_id: account.id.clone(),
            thread_id: thread.clone(),
            mode: mode.to_string(),
            through: DeskDismissal {
                through_date: date,
                through_id: newest,
                through_count: 2,
                covered: None,
            },
        };
        store.mark_mode_done(&[mark("messages", 7)]).await.unwrap();

        let messages = store
            .mode_done_marks(&account.id, "messages")
            .await
            .unwrap();
        assert_eq!(messages[&thread].through_date, 7);
        assert_eq!(messages[&thread].through_id, newest);
        assert!(store
            .mode_done_marks(&account.id, "updates")
            .await
            .unwrap()
            .is_empty());

        let key = (account.id.clone(), thread.clone(), "messages".to_string());
        let updates_key = (account.id.clone(), thread.clone(), "updates".to_string());
        let priors = store.mode_done_priors(&[key, updates_key]).await.unwrap();
        assert_eq!(
            priors[0].prior.as_ref().map(|row| row.through_date),
            Some(7)
        );
        assert!(priors[1].prior.is_none());

        store
            .mark_mode_done(&[mark("messages", 9), mark("updates", 9)])
            .await
            .unwrap();
        store.put_back_mode_done(&priors).await.unwrap();
        let all = store
            .mode_done_for_threads(&account.id, std::slice::from_ref(&thread))
            .await
            .unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[&(thread.clone(), "messages".to_string())].through_date,
            7
        );
    }
}
