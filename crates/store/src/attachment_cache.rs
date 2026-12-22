use crate::{decode_id, encode_json};
use mxr_core::id::{AccountId, AttachmentId, MessageId};
use sqlx::Row;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentToDownload {
    pub message_id: MessageId,
    pub attachment_id: AttachmentId,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedAttachment {
    pub row_id: String,
    pub path: PathBuf,
}

impl super::Store {
    pub async fn attachments_to_download(
        &self,
        account_id: &AccountId,
        skip: &[AttachmentId],
        limit: u32,
    ) -> Result<Vec<AttachmentToDownload>, sqlx::Error> {
        sqlx::query(
            "SELECT a.id, a.message_id, a.size_bytes
             FROM attachments a
             JOIN messages m ON m.id = a.message_id
             WHERE a.local_path IS NULL
               AND m.account_id = ?1
               AND a.id NOT IN (SELECT value FROM json_each(?2))
             ORDER BY m.sort_date DESC, a.rowid
             LIMIT ?3",
        )
        .bind(account_id.as_str())
        .bind(encode_json(&skip)?)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?
        .iter()
        .map(|row| {
            Ok(AttachmentToDownload {
                message_id: decode_id(row.try_get::<&str, _>("message_id")?)?,
                attachment_id: decode_id(row.try_get::<&str, _>("id")?)?,
                size_bytes: u64::try_from(row.try_get::<i64, _>("size_bytes")?).unwrap_or(0),
            })
        })
        .collect()
    }

    pub async fn messages_missing_attachments(
        &self,
        account_id: &AccountId,
        provider_ids: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, sqlx::Error> {
        let missing: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT m.provider_id
             FROM json_each(?2) wanted
             CROSS JOIN messages m ON m.account_id = ?1 AND m.provider_id = wanted.value
             JOIN attachments a ON a.message_id = m.id
             WHERE a.local_path IS NULL",
        )
        .bind(account_id.as_str())
        .bind(encode_json(provider_ids)?)
        .fetch_all(self.reader())
        .await?;
        Ok(missing.into_iter().collect())
    }

    pub async fn cached_attachments(&self) -> Result<Vec<CachedAttachment>, sqlx::Error> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT id, local_path FROM attachments WHERE local_path IS NOT NULL")
                .fetch_all(self.reader())
                .await?;
        Ok(rows
            .into_iter()
            .map(|(row_id, path)| CachedAttachment {
                row_id,
                path: PathBuf::from(path),
            })
            .collect())
    }

    pub async fn forget_cached_attachment(
        &self,
        row_id: &str,
        path: &Path,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE attachments SET local_path = NULL WHERE id = ?1 AND local_path = ?2")
            .bind(row_id)
            .bind(path.to_string_lossy().to_string())
            .execute(self.writer())
            .await?;
        Ok(())
    }
}
