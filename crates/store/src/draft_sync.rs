use crate::{decode_id, decode_json, decode_timestamp, encode_json};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, DraftId};
use mxr_core::types::{DraftConflictSnapshot, DraftStatus, DraftSyncInfo, DraftSyncState};
use sqlx::Row;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSyncRecord {
    pub info: DraftSyncInfo,
    pub synced_content_hash: Option<String>,
    pub message_id_header: Option<String>,
    pub local_revision: i64,
    pub status: DraftStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingProviderDraftDeletion {
    pub id: String,
    pub account_id: AccountId,
    pub provider_draft_id: String,
    pub message_id_header: Option<String>,
    pub reason: String,
    pub last_error: Option<String>,
    pub attempts: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn decode_sync_record(row: &sqlx::sqlite::SqliteRow) -> Result<DraftSyncRecord, sqlx::Error> {
    let draft_id = decode_id(&row.get::<String, _>("id"))?;
    let account_id = decode_id(&row.get::<String, _>("account_id"))?;
    let state = DraftSyncState::from_db_str(&row.get::<String, _>("sync_state"));
    let provider_draft_id: Option<String> = row.get("provider_draft_id");
    let provider_draft_revision: Option<String> = row.get("provider_draft_revision");
    let synced_local_revision: Option<i64> = row.get("synced_local_revision");
    let synced_content_hash: Option<String> = row.get("synced_content_hash");
    let sync_error: Option<String> = row.get("sync_error");
    let last_synced_at = row
        .get::<Option<i64>, _>("last_synced_at")
        .map(decode_timestamp)
        .transpose()?;
    let conflict = row
        .get::<Option<String>, _>("conflict_remote_draft_json")
        .as_deref()
        .map(decode_json::<DraftConflictSnapshot>)
        .transpose()?;
    let message_id_header: Option<String> = row.get("message_id_header");
    let local_revision: i64 = row.get("revision");
    let status_raw: String = row.get("status");
    let status = DraftStatus::from_db_str(&status_raw).unwrap_or(DraftStatus::Draft);

    Ok(DraftSyncRecord {
        info: DraftSyncInfo {
            draft_id,
            account_id,
            state,
            provider_draft_id,
            provider_draft_revision,
            synced_local_revision,
            last_synced_at,
            sync_error,
            conflict,
        },
        synced_content_hash,
        message_id_header,
        local_revision,
        status,
    })
}

macro_rules! select_sync_sql {
    ($tail:literal) => {
        concat!(
            "SELECT id, account_id, revision, status, message_id_header, \
             provider_draft_id, provider_draft_revision, \
             sync_state, synced_local_revision, synced_content_hash, \
             sync_error, last_synced_at, conflict_remote_draft_json \
             FROM drafts ",
            $tail
        )
    };
}

impl super::Store {
    pub async fn get_draft_sync_record(
        &self,
        id: &DraftId,
    ) -> Result<Option<DraftSyncRecord>, sqlx::Error> {
        let row = sqlx::query(select_sync_sql!("WHERE id = ?"))
            .bind(id.as_str())
            .fetch_optional(self.reader())
            .await?;
        row.as_ref().map(decode_sync_record).transpose()
    }

    pub async fn get_draft_sync_info(
        &self,
        id: &DraftId,
    ) -> Result<Option<DraftSyncInfo>, sqlx::Error> {
        Ok(self.get_draft_sync_record(id).await?.map(|r| r.info))
    }

    pub async fn list_draft_sync_infos(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<DraftSyncInfo>, sqlx::Error> {
        let rows = match account_id {
            Some(account_id) => {
                sqlx::query(select_sync_sql!(
                    "WHERE account_id = ? ORDER BY updated_at DESC"
                ))
                .bind(account_id.as_str())
                .fetch_all(self.reader())
                .await?
            }
            None => {
                sqlx::query(select_sync_sql!("ORDER BY updated_at DESC"))
                    .fetch_all(self.reader())
                    .await?
            }
        };
        rows.iter()
            .map(|row| decode_sync_record(row).map(|record| record.info))
            .collect()
    }

    pub async fn list_drafts_for_reconcile(
        &self,
        account_id: &AccountId,
    ) -> Result<Vec<DraftSyncRecord>, sqlx::Error> {
        let rows = sqlx::query(select_sync_sql!(
            "WHERE account_id = ? AND status = 'draft' AND (provider_draft_id IS NOT NULL OR sync_state IN ('syncing', 'failed', 'conflicted')) ORDER BY updated_at ASC"
        ))
        .bind(account_id.as_str())
        .fetch_all(self.reader())
        .await?;
        rows.iter().map(decode_sync_record).collect()
    }

    pub async fn list_pending_draft_uploads(
        &self,
        account_id: Option<&AccountId>,
        include_failed: bool,
    ) -> Result<Vec<DraftSyncRecord>, sqlx::Error> {
        let rows = match (account_id, include_failed) {
            (Some(account_id), true) => {
                sqlx::query(select_sync_sql!(
                    "WHERE account_id = ? AND status = 'draft' AND sync_state IN ('syncing', 'failed') ORDER BY updated_at ASC"
                ))
                .bind(account_id.as_str())
                .fetch_all(self.reader())
                .await?
            }
            (Some(account_id), false) => {
                sqlx::query(select_sync_sql!(
                    "WHERE account_id = ? AND status = 'draft' AND sync_state = 'syncing' ORDER BY updated_at ASC"
                ))
                .bind(account_id.as_str())
                .fetch_all(self.reader())
                .await?
            }
            (None, true) => {
                sqlx::query(select_sync_sql!(
                    "WHERE status = 'draft' AND sync_state IN ('syncing', 'failed') ORDER BY updated_at ASC"
                ))
                .fetch_all(self.reader())
                .await?
            }
            (None, false) => {
                sqlx::query(select_sync_sql!(
                    "WHERE status = 'draft' AND sync_state = 'syncing' ORDER BY updated_at ASC"
                ))
                .fetch_all(self.reader())
                .await?
            }
        };
        rows.iter().map(decode_sync_record).collect()
    }

    pub async fn mark_draft_syncing(&self, id: &DraftId) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE drafts
                SET sync_state = 'syncing',
                    sync_error = NULL
              WHERE id = ? AND status = 'draft' AND sync_state != 'conflicted'",
        )
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn mark_draft_local_only(&self, id: &DraftId) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE drafts
                SET sync_state = 'local_only',
                    sync_error = NULL
              WHERE id = ? AND provider_draft_id IS NULL",
        )
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn mark_draft_synced(
        &self,
        id: &DraftId,
        provider_draft_id: &str,
        provider_draft_revision: Option<&str>,
        synced_local_revision: i64,
        synced_content_hash: &str,
        keep_syncing: bool,
    ) -> Result<bool, sqlx::Error> {
        let next_state = if keep_syncing {
            DraftSyncState::Syncing.as_db_str()
        } else {
            DraftSyncState::Synced.as_db_str()
        };
        let now = Utc::now().timestamp();
        let result = sqlx::query(
            "UPDATE drafts
                SET provider_draft_id = ?,
                    provider_draft_revision = ?,
                    sync_state = ?,
                    synced_local_revision = ?,
                    synced_content_hash = ?,
                    sync_error = NULL,
                    last_synced_at = ?,
                    conflict_remote_revision = NULL,
                    conflict_remote_draft_json = NULL
              WHERE id = ? AND status = 'draft'",
        )
        .bind(provider_draft_id)
        .bind(provider_draft_revision)
        .bind(next_state)
        .bind(synced_local_revision)
        .bind(synced_content_hash)
        .bind(now)
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn mark_draft_sync_failed(
        &self,
        id: &DraftId,
        error: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE drafts
                SET sync_state = 'failed',
                    sync_error = ?
              WHERE id = ? AND status = 'draft' AND sync_state != 'conflicted'",
        )
        .bind(error)
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn mark_draft_conflicted(
        &self,
        id: &DraftId,
        remote_revision: Option<&str>,
        conflict: &DraftConflictSnapshot,
    ) -> Result<bool, sqlx::Error> {
        let conflict_json = encode_json(conflict)?;
        let result = sqlx::query(
            "UPDATE drafts
                SET sync_state = 'conflicted',
                    sync_error = NULL,
                    conflict_remote_revision = ?,
                    conflict_remote_draft_json = ?
              WHERE id = ? AND status = 'draft'",
        )
        .bind(remote_revision)
        .bind(conflict_json)
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn clear_draft_conflict(
        &self,
        id: &DraftId,
        next_state: DraftSyncState,
        new_provider_revision: Option<&str>,
        clear_link: bool,
    ) -> Result<bool, sqlx::Error> {
        let result = if clear_link {
            sqlx::query(
                "UPDATE drafts
                    SET sync_state = ?,
                        sync_error = NULL,
                        provider_draft_id = NULL,
                        provider_draft_revision = NULL,
                        synced_local_revision = NULL,
                        synced_content_hash = NULL,
                        conflict_remote_revision = NULL,
                        conflict_remote_draft_json = NULL
                  WHERE id = ? AND status = 'draft'",
            )
            .bind(next_state.as_db_str())
            .bind(id.as_str())
            .execute(self.writer())
            .await?
        } else {
            sqlx::query(
                "UPDATE drafts
                    SET sync_state = ?,
                        sync_error = NULL,
                        provider_draft_revision = COALESCE(?, provider_draft_revision),
                        conflict_remote_revision = NULL,
                        conflict_remote_draft_json = NULL
                  WHERE id = ? AND status = 'draft'",
            )
            .bind(next_state.as_db_str())
            .bind(new_provider_revision)
            .bind(id.as_str())
            .execute(self.writer())
            .await?
        };
        Ok(result.rows_affected() == 1)
    }

    pub async fn delete_draft_and_queue_provider_deletion(
        &self,
        id: &DraftId,
        expected_revision: i64,
        reason: &str,
    ) -> Result<(bool, Option<String>), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT account_id, provider_draft_id, message_id_header
               FROM drafts
              WHERE id = ? AND revision = ? AND status = 'draft'",
        )
        .bind(id.as_str())
        .bind(expected_revision)
        .fetch_optional(&mut *tx)
        .await?;

        let Some((account_id, provider_draft_id, message_id_header)) = row else {
            return Ok((false, None));
        };

        let deleted =
            sqlx::query("DELETE FROM drafts WHERE id = ? AND revision = ? AND status = 'draft'")
                .bind(id.as_str())
                .bind(expected_revision)
                .execute(&mut *tx)
                .await?;
        if deleted.rows_affected() != 1 {
            return Ok((false, None));
        }

        let queued_id = if let Some(provider_draft_id) = provider_draft_id {
            let deletion_id = uuid::Uuid::now_v7().to_string();
            let now = Utc::now().timestamp();
            sqlx::query(
                "INSERT INTO pending_provider_draft_deletions
                    (id, account_id, provider_draft_id, message_id_header, reason, attempts, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, 0, ?, ?)",
            )
            .bind(&deletion_id)
            .bind(&account_id)
            .bind(&provider_draft_id)
            .bind(&message_id_header)
            .bind(reason)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            Some(deletion_id)
        } else {
            None
        };

        tx.commit().await?;
        Ok((true, queued_id))
    }

    pub async fn delete_sent_draft_and_queue_provider_deletion(
        &self,
        id: &DraftId,
        fallback_message_id_header: Option<&str>,
        reason: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        let existing = sqlx::query(
            "SELECT account_id, provider_draft_id, message_id_header
               FROM drafts
              WHERE id = ?",
        )
        .bind(id.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = existing else {
            return Ok(None);
        };
        let account_id: String = row.try_get("account_id")?;
        let provider_draft_id: Option<String> = row.try_get("provider_draft_id")?;
        let message_id_header: Option<String> = row
            .try_get::<Option<String>, _>("message_id_header")?
            .or_else(|| fallback_message_id_header.map(str::to_string));

        let queued_id = if let Some(provider_draft_id) = provider_draft_id {
            let deletion_id = uuid::Uuid::now_v7().to_string();
            let now = Utc::now().timestamp();
            sqlx::query(
                "INSERT INTO pending_provider_draft_deletions
                    (id, account_id, provider_draft_id, message_id_header, reason, attempts, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, 0, ?, ?)",
            )
            .bind(&deletion_id)
            .bind(&account_id)
            .bind(&provider_draft_id)
            .bind(&message_id_header)
            .bind(reason)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            Some(deletion_id)
        } else {
            None
        };

        sqlx::query("DELETE FROM drafts WHERE id = ?")
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(queued_id)
    }

    pub async fn enqueue_provider_draft_deletion(
        &self,
        account_id: &AccountId,
        provider_draft_id: &str,
        message_id_header: Option<&str>,
        reason: &str,
    ) -> Result<String, sqlx::Error> {
        let deletion_id = uuid::Uuid::now_v7().to_string();
        let now = Utc::now().timestamp();
        sqlx::query(
            "INSERT INTO pending_provider_draft_deletions
                (id, account_id, provider_draft_id, message_id_header, reason, attempts, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 0, ?, ?)",
        )
        .bind(&deletion_id)
        .bind(account_id.as_str())
        .bind(provider_draft_id)
        .bind(message_id_header)
        .bind(reason)
        .bind(now)
        .bind(now)
        .execute(self.writer())
        .await?;
        Ok(deletion_id)
    }

    pub async fn list_pending_provider_draft_deletions(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<PendingProviderDraftDeletion>, sqlx::Error> {
        let rows = match account_id {
            Some(account_id) => {
                sqlx::query(
                    "SELECT id, account_id, provider_draft_id, message_id_header, reason,
                            last_error, attempts, created_at, updated_at
                       FROM pending_provider_draft_deletions
                      WHERE account_id = ?
                      ORDER BY created_at ASC",
                )
                .bind(account_id.as_str())
                .fetch_all(self.reader())
                .await?
            }
            None => {
                sqlx::query(
                    "SELECT id, account_id, provider_draft_id, message_id_header, reason,
                            last_error, attempts, created_at, updated_at
                       FROM pending_provider_draft_deletions
                      ORDER BY created_at ASC",
                )
                .fetch_all(self.reader())
                .await?
            }
        };

        rows.into_iter()
            .map(|r| {
                Ok(PendingProviderDraftDeletion {
                    id: r.get("id"),
                    account_id: decode_id(&r.get::<String, _>("account_id"))?,
                    provider_draft_id: r.get("provider_draft_id"),
                    message_id_header: r.get("message_id_header"),
                    reason: r.get("reason"),
                    last_error: r.get("last_error"),
                    attempts: r.get("attempts"),
                    created_at: decode_timestamp(r.get::<i64, _>("created_at"))?,
                    updated_at: decode_timestamp(r.get::<i64, _>("updated_at"))?,
                })
            })
            .collect()
    }

    pub async fn remove_pending_provider_draft_deletion(
        &self,
        id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM pending_provider_draft_deletions WHERE id = ?")
            .bind(id)
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn record_pending_provider_draft_deletion_error(
        &self,
        id: &str,
        error: &str,
    ) -> Result<(), sqlx::Error> {
        let now = Utc::now().timestamp();
        sqlx::query(
            "UPDATE pending_provider_draft_deletions
                SET last_error = ?,
                    attempts = attempts + 1,
                    updated_at = ?
              WHERE id = ?",
        )
        .bind(error)
        .bind(now)
        .bind(id)
        .execute(self.writer())
        .await?;
        Ok(())
    }
}
