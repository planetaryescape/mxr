use crate::{decode_id, decode_json, decode_timestamp, encode_json, trace_lookup, trace_query};
use mxr_core::id::*;
use mxr_core::types::*;
use sqlx::Row;

type CachedBodyTexts = std::collections::HashMap<MessageId, (Option<String>, Option<String>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoAttachmentToFetch {
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub attachment_id: String,
    pub size_bytes: i64,
}

pub type DeliveryAttachmentToFetch = TodoAttachmentToFetch;

const EVIDENCE_TEXT_LIMIT: usize = 8192;

pub(crate) const EVIDENCE_PAGE: &str =
    "(SELECT substr(text_html, 1, 131072) FROM bodies WHERE message_id = m.id)";

pub(crate) const EVIDENCE_FILES: &str = "(SELECT json_group_array(filename) FROM attachments
        WHERE message_id = m.id AND disposition <> 'inline')";

pub(crate) const EVIDENCE_SAME_DOMAIN: &str = "EXISTS (SELECT 1 FROM account_addresses own
        WHERE own.account_id = m.account_id
          AND lower(substr(own.email, instr(own.email, '@'))) = lower(substr(m.from_email, instr(m.from_email, '@'))))";

pub(crate) fn evidence_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<mxr_core::mail_evidence::MailEvidence, sqlx::Error> {
    let metadata: MessageMetadata = row
        .try_get::<Option<String>, _>("evidence_metadata")?
        .as_deref()
        .map(decode_json)
        .transpose()?
        .unwrap_or_default();
    let mut evidence =
        mxr_core::mail_evidence::MailEvidence::cached(&metadata, row.try_get("evidence_text")?);
    evidence.headers.is_reply |= row
        .try_get::<Option<String>, _>("evidence_reply")?
        .is_some_and(|id| mxr_core::mail_evidence::has_reply_reference(&id));
    evidence.thread_correspondence = row.try_get("evidence_thread_correspondence")?;
    evidence.previous_text = row.try_get("evidence_previous_text")?;
    let has_plain = evidence
        .text
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty());
    if let Some(page) = row.try_get::<Option<String>, _>("evidence_page")? {
        if has_plain {
            evidence.html_page = Some(mxr_core::mail_evidence::page_read(&page, 0));
        } else {
            let parsed = mxr_core::mail_evidence::page_read(&page, EVIDENCE_TEXT_LIMIT);
            evidence.page_text = Some(parsed.text.clone());
            evidence.html_page = Some(parsed);
        }
    }
    evidence.files = row
        .try_get::<Option<String>, _>("evidence_files")?
        .as_deref()
        .map(decode_json)
        .transpose()?
        .unwrap_or_default();
    evidence.same_domain = row.try_get("evidence_same_domain")?;
    Ok(evidence)
}

fn attachment_meta_from_row(r: &sqlx::sqlite::SqliteRow) -> Result<AttachmentMeta, sqlx::Error> {
    Ok(AttachmentMeta {
        id: decode_id(r.try_get::<&str, _>("id")?)?,
        message_id: decode_id(r.try_get::<&str, _>("message_id")?)?,
        filename: r.try_get("filename")?,
        mime_type: r.try_get("mime_type")?,
        disposition: decode_attachment_disposition(r.try_get::<&str, _>("disposition")?)?,
        content_id: r.try_get("content_id")?,
        content_location: r.try_get("content_location")?,
        size_bytes: r.try_get::<i64, _>("size_bytes")? as u64,
        local_path: r
            .try_get::<Option<String>, _>("local_path")?
            .map(std::path::PathBuf::from),
        provider_id: r.try_get("provider_id")?,
    })
}

fn message_body_from_row(
    row: &sqlx::sqlite::SqliteRow,
    attachments: Vec<AttachmentMeta>,
) -> Result<MessageBody, sqlx::Error> {
    let metadata_json: String = row.try_get("metadata_json")?;
    Ok(MessageBody {
        message_id: decode_id(row.try_get::<&str, _>("message_id")?)?,
        text_plain: row.try_get("text_plain")?,
        text_html: row.try_get("text_html")?,
        attachments,
        fetched_at: decode_timestamp(row.try_get("fetched_at")?)?,
        metadata: decode_json(&metadata_json)?,
    })
}

impl super::Store {
    /// Body text for a bounded set of trusted message IDs. Previews need no
    /// attachment metadata or parsed message headers; missing bodies stay absent.
    pub async fn body_texts(&self, ids: &[MessageId]) -> Result<CachedBodyTexts, sqlx::Error> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT b.message_id, b.text_plain, b.text_html FROM (SELECT DISTINCT value FROM json_each(?1)) wanted
             CROSS JOIN bodies b ON b.message_id = wanted.value"
        ).bind(encode_json(&ids)?).fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(id, plain, html)| Ok((decode_id(&id)?, (plain, html))))
            .collect()
    }

    pub async fn set_attachment_cache(
        &self,
        message_id: &MessageId,
        attachment_id: &AttachmentId,
        path: &std::path::Path,
        size_bytes: u64,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let result = sqlx::query(
            "UPDATE attachments SET local_path = ?, size_bytes = ? WHERE message_id = ? AND id = ?",
        )
        .bind(path.to_string_lossy().to_string())
        .bind(i64::try_from(size_bytes).unwrap_or(i64::MAX))
        .bind(message_id.as_str())
        .bind(attachment_id.as_str())
        .execute(&mut *tx)
        .await?;
        let updated = result.rows_affected() == 1;
        if updated {
            sqlx::query("UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
                 SELECT account_id, thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
                 FROM messages
                 WHERE id = ?1 AND EXISTS (SELECT 1 FROM accounts own WHERE own.id = messages.account_id)
                 ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1",
            )
            .bind(message_id.as_str())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(updated)
    }

    pub async fn downloaded_attachments_for_messages(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<std::collections::HashMap<MessageId, Vec<AttachmentMeta>>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows = sqlx::query(
            "SELECT a.id, a.message_id, a.filename, a.mime_type, a.disposition,
                    a.content_id, a.content_location, a.size_bytes, a.local_path, a.provider_id
             FROM attachments a
             JOIN messages m ON m.id = a.message_id
             WHERE m.account_id = ?1
               AND m.id IN (SELECT value FROM json_each(?2))
               AND a.local_path IS NOT NULL
               AND a.disposition <> 'inline'
             ORDER BY a.message_id, a.id",
        )
        .bind(account.as_str())
        .bind(encode_json(&ids)?)
        .fetch_all(self.reader())
        .await?;
        let mut by_message: std::collections::HashMap<MessageId, Vec<AttachmentMeta>> =
            std::collections::HashMap::new();
        for row in &rows {
            let att = attachment_meta_from_row(row)?;
            by_message
                .entry(att.message_id.clone())
                .or_default()
                .push(att);
        }
        Ok(by_message)
    }

    pub async fn cached_attachments_bytes(&self) -> Result<i64, sqlx::Error> {
        let total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(size_bytes) FROM attachments WHERE local_path IS NOT NULL",
        )
        .fetch_one(self.reader())
        .await?;
        Ok(total.unwrap_or(0))
    }

    pub async fn todo_attachments_to_fetch(
        &self,
        message_ids: Option<&[MessageId]>,
        since: chrono::DateTime<chrono::Utc>,
        max_bytes: i64,
        limit: u32,
    ) -> Result<Vec<TodoAttachmentToFetch>, sqlx::Error> {
        macro_rules! doc_and_hint_sql {
            () => {
                " AND (LOWER(a.mime_type) IN (
                     'application/pdf',
                     'text/plain',
                     'text/html',
                     'text/csv',
                     'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
                     'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
                 ) OR LOWER(a.filename) LIKE '%.pdf'
                   OR LOWER(a.filename) LIKE '%.txt'
                   OR LOWER(a.filename) LIKE '%.html'
                   OR LOWER(a.filename) LIKE '%.htm'
                   OR LOWER(a.filename) LIKE '%.docx'
                   OR LOWER(a.filename) LIKE '%.xlsx'
                   OR LOWER(a.filename) LIKE '%.csv')
                 AND (
                     LOWER(a.filename) LIKE '%invoice%'
                     OR LOWER(a.filename) LIKE '%inv-%'
                     OR LOWER(a.filename) LIKE '%inv_%'
                     OR LOWER(a.filename) LIKE '%bill%'
                     OR LOWER(a.filename) LIKE '%statement%'
                     OR LOWER(a.filename) LIKE '%payment%'
                     OR LOWER(a.filename) LIKE '%levy%'
                     OR LOWER(a.filename) LIKE '%account%'
                     OR LOWER(a.filename) LIKE '%utility%'
                     OR LOWER(a.filename) LIKE '%rent%'
                     OR LOWER(a.filename) LIKE '%tax%'
                     OR LOWER(a.filename) LIKE '%fee%'
                     OR LOWER(a.filename) LIKE '%remittance%'
                     OR LOWER(m.subject) LIKE '%invoice%'
                     OR LOWER(m.subject) LIKE '%bill%'
                     OR LOWER(m.subject) LIKE '%statement%'
                     OR LOWER(m.subject) LIKE '%payment%'
                     OR LOWER(m.subject) LIKE '%levy%'
                     OR LOWER(m.subject) LIKE '%due%'
                     OR LOWER(m.subject) LIKE '%pay%'
                     OR LOWER(m.subject) LIKE '%account%'
                     OR LOWER(m.snippet) LIKE '%invoice%'
                     OR LOWER(m.snippet) LIKE '%attached%'
                     OR LOWER(m.snippet) LIKE '%payment%'
                     OR LOWER(m.snippet) LIKE '%amount due%'
                     OR LOWER(m.snippet) LIKE '%please pay%'
                 )"
            };
        }
        let rows = if let Some(ids) = message_ids {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            sqlx::query(concat!(
                "SELECT m.account_id, a.message_id, a.id AS attachment_id, a.size_bytes
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 WHERE m.id IN (SELECT value FROM json_each(?1))
                   AND m.direction = 'inbound'
                   AND (m.flags & 48) = 0
                   AND a.local_path IS NULL
                   AND a.disposition <> 'inline'
                   AND a.size_bytes <= ?2",
                doc_and_hint_sql!(),
                " ORDER BY m.date DESC, a.id ASC LIMIT ?3"
            ))
            .bind(encode_json(&ids)?)
            .bind(max_bytes)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(concat!(
                "SELECT m.account_id, a.message_id, a.id AS attachment_id, a.size_bytes
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 JOIN accounts acc ON acc.id = m.account_id AND acc.enabled = 1
                 WHERE m.direction = 'inbound'
                   AND (m.flags & 48) = 0
                   AND m.date >= ?1
                   AND a.local_path IS NULL
                   AND a.disposition <> 'inline'
                   AND a.size_bytes <= ?2",
                doc_and_hint_sql!(),
                " ORDER BY m.date DESC, a.id ASC LIMIT ?3"
            ))
            .bind(since.timestamp())
            .bind(max_bytes)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?
        };
        rows.iter()
            .map(|row| {
                Ok(TodoAttachmentToFetch {
                    account_id: decode_id(&row.try_get::<String, _>("account_id")?)?,
                    message_id: decode_id(&row.try_get::<String, _>("message_id")?)?,
                    attachment_id: row.try_get("attachment_id")?,
                    size_bytes: row.try_get("size_bytes")?,
                })
            })
            .collect()
    }

    pub async fn delivery_attachments_to_fetch(
        &self,
        message_ids: Option<&[MessageId]>,
        since: chrono::DateTime<chrono::Utc>,
        max_bytes: i64,
        limit: u32,
    ) -> Result<Vec<DeliveryAttachmentToFetch>, sqlx::Error> {
        macro_rules! delivery_doc_and_hint_sql {
            () => {
                " AND (LOWER(a.mime_type) IN (
                     'application/pdf',
                     'text/plain',
                     'text/html',
                     'application/vnd.openxmlformats-officedocument.wordprocessingml.document'
                 ) OR LOWER(a.filename) LIKE '%.pdf'
                   OR LOWER(a.filename) LIKE '%.txt'
                   OR LOWER(a.filename) LIKE '%.html'
                   OR LOWER(a.filename) LIKE '%.htm'
                   OR LOWER(a.filename) LIKE '%.docx')
                 AND (
                     LOWER(a.filename) LIKE '%dispatch%'
                     OR LOWER(a.filename) LIKE '%despatch%'
                     OR LOWER(a.filename) LIKE '%shipping%'
                     OR LOWER(a.filename) LIKE '%shipment%'
                     OR LOWER(a.filename) LIKE '%delivery%'
                     OR LOWER(a.filename) LIKE '%parcel%'
                     OR LOWER(a.filename) LIKE '%packing%'
                     OR LOWER(a.filename) LIKE '%tracking%'
                     OR LOWER(a.filename) LIKE '%consignment%'
                     OR LOWER(a.filename) LIKE '%waybill%'
                     OR LOWER(a.filename) LIKE '%manifest%'
                     OR LOWER(a.filename) LIKE '%order%'
                     OR LOWER(a.filename) LIKE '%docket%'
                     OR LOWER(a.filename) LIKE '%proof%'
                     OR LOWER(m.subject) LIKE '%dispatch%'
                     OR LOWER(m.subject) LIKE '%despatch%'
                     OR LOWER(m.subject) LIKE '%shipped%'
                     OR LOWER(m.subject) LIKE '%shipping%'
                     OR LOWER(m.subject) LIKE '%shipment%'
                     OR LOWER(m.subject) LIKE '%delivery%'
                     OR LOWER(m.subject) LIKE '%parcel%'
                     OR LOWER(m.subject) LIKE '%package%'
                     OR LOWER(m.subject) LIKE '%tracking%'
                     OR LOWER(m.subject) LIKE '%consignment%'
                     OR LOWER(m.subject) LIKE '%courier%'
                     OR LOWER(m.subject) LIKE '%order%'
                     OR LOWER(m.subject) LIKE '%arriving%'
                     OR LOWER(m.subject) LIKE '%packing slip%'
                     OR LOWER(m.snippet) LIKE '%dispatch%'
                     OR LOWER(m.snippet) LIKE '%despatch%'
                     OR LOWER(m.snippet) LIKE '%shipped%'
                     OR LOWER(m.snippet) LIKE '%tracking%'
                     OR LOWER(m.snippet) LIKE '%parcel%'
                     OR LOWER(m.snippet) LIKE '%delivery%'
                     OR LOWER(m.snippet) LIKE '%consignment%'
                     OR LOWER(m.snippet) LIKE '%packing slip%'
                 )"
            };
        }
        let rows = if let Some(ids) = message_ids {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            sqlx::query(concat!(
                "SELECT m.account_id, a.message_id, a.id AS attachment_id, a.size_bytes
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 WHERE m.id IN (SELECT value FROM json_each(?1))
                   AND m.direction = 'inbound'
                   AND (m.flags & 48) = 0
                   AND a.local_path IS NULL
                   AND a.disposition <> 'inline'
                   AND a.size_bytes <= ?2",
                delivery_doc_and_hint_sql!(),
                " ORDER BY m.date DESC, a.id ASC LIMIT ?3"
            ))
            .bind(encode_json(&ids)?)
            .bind(max_bytes)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query(concat!(
                "SELECT m.account_id, a.message_id, a.id AS attachment_id, a.size_bytes
                 FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 JOIN accounts acc ON acc.id = m.account_id AND acc.enabled = 1
                 WHERE m.direction = 'inbound'
                   AND (m.flags & 48) = 0
                   AND m.date >= ?1
                   AND a.local_path IS NULL
                   AND a.disposition <> 'inline'
                   AND a.size_bytes <= ?2",
                delivery_doc_and_hint_sql!(),
                " ORDER BY m.date DESC, a.id ASC LIMIT ?3"
            ))
            .bind(since.timestamp())
            .bind(max_bytes)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?
        };
        rows.iter()
            .map(|row| {
                Ok(DeliveryAttachmentToFetch {
                    account_id: decode_id(&row.try_get::<String, _>("account_id")?)?,
                    message_id: decode_id(&row.try_get::<String, _>("message_id")?)?,
                    attachment_id: row.try_get("attachment_id")?,
                    size_bytes: row.try_get("size_bytes")?,
                })
            })
            .collect()
    }

    pub async fn get_body(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<MessageBody>, sqlx::Error> {
        let mid = message_id.as_str();
        let started_at = std::time::Instant::now();
        let row = sqlx::query(
            r#"SELECT message_id, text_plain, text_html, fetched_at, metadata_json FROM bodies WHERE message_id = ?"#,
        )
        .bind(&mid)
        .fetch_optional(self.reader())
        .await?;
        trace_lookup("body.get_body", started_at, row.is_some());

        let row = match row {
            Some(r) => r,
            None => return Ok(None),
        };

        let att_mid = message_id.as_str();
        let started_at = std::time::Instant::now();
        let attachments_rows = sqlx::query(
            r#"SELECT id, message_id, filename, mime_type, disposition, content_id, content_location, size_bytes, local_path, provider_id FROM attachments WHERE message_id = ?"#,
        )
        .bind(att_mid)
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "body.get_body.attachments",
            started_at,
            attachments_rows.len(),
        );

        let attachments = attachments_rows
            .iter()
            .map(attachment_meta_from_row)
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(Some(message_body_from_row(&row, attachments)?))
    }

    /// Full bodies, with attachment metadata, for a bounded set of messages.
    /// Two queries for the whole set, where `get_body` is two per message.
    /// Messages without a stored body are absent from the map.
    pub async fn bodies_for_messages(
        &self,
        ids: &[MessageId],
    ) -> Result<std::collections::HashMap<MessageId, MessageBody>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let wanted = encode_json(&ids)?;
        let started_at = std::time::Instant::now();
        let body_rows = sqlx::query(
            "SELECT b.message_id, b.text_plain, b.text_html, b.fetched_at, b.metadata_json
             FROM json_each(?1) wanted
             JOIN bodies b ON b.message_id = wanted.value",
        )
        .bind(&wanted)
        .fetch_all(self.reader())
        .await?;
        trace_query("body.bodies_for_messages", started_at, body_rows.len());

        let attachment_rows = sqlx::query(
            "SELECT a.id, a.message_id, a.filename, a.mime_type, a.disposition, a.content_id,
                    a.content_location, a.size_bytes, a.local_path, a.provider_id
             FROM json_each(?1) wanted
             JOIN attachments a ON a.message_id = wanted.value",
        )
        .bind(&wanted)
        .fetch_all(self.reader())
        .await?;

        let mut attachments: std::collections::HashMap<MessageId, Vec<AttachmentMeta>> =
            std::collections::HashMap::new();
        for row in &attachment_rows {
            let meta = attachment_meta_from_row(row)?;
            attachments
                .entry(meta.message_id.clone())
                .or_default()
                .push(meta);
        }

        body_rows
            .iter()
            .map(|row| {
                let message_id: MessageId = decode_id(row.try_get::<&str, _>("message_id")?)?;
                let body = message_body_from_row(
                    row,
                    attachments.remove(&message_id).unwrap_or_default(),
                )?;
                Ok((message_id, body))
            })
            .collect()
    }

    pub async fn insert_body(&self, body: &MessageBody) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        insert_body_tx(&mut tx, body).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Body, attachment, and calendar writes against an open connection so a
/// page of synced messages can share one transaction. Reads go through the
/// same connection: inside an uncommitted transaction the reader pool
/// cannot see the message row this body belongs to.
pub(crate) async fn insert_body_tx(
    conn: &mut sqlx::SqliteConnection,
    body: &MessageBody,
) -> Result<(), sqlx::Error> {
    let fetched_at = body.fetched_at.timestamp();
    let mid = body.message_id.as_str();
    let mut metadata = body.metadata.clone();
    metadata.list_id = mxr_core::mail_evidence::MailEvidence::cached(&metadata, None)
        .headers
        .list_id;
    let metadata_json = encode_json(&metadata)?;
    let cached = cached_attachments_tx(conn, body).await?;

    sqlx::query(
        "INSERT OR REPLACE INTO bodies (message_id, text_plain, text_html, fetched_at, metadata_json) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&mid)
    .bind(&body.text_plain)
    .bind(&body.text_html)
    .bind(fetched_at)
    .bind(metadata_json)
    .execute(&mut *conn)
    .await?;

    if let Some(list_id) = metadata.list_id.as_ref() {
        sqlx::query("UPDATE messages SET list_id = ? WHERE id = ?")
            .bind(list_id)
            .bind(&mid)
            .execute(&mut *conn)
            .await?;
    }

    sqlx::query("DELETE FROM attachments WHERE message_id = ?")
        .bind(&mid)
        .execute(&mut *conn)
        .await?;

    for (index, att) in body.attachments.iter().enumerate() {
        let cached = cached
            .get(index)
            .filter(|cached| att.local_path.is_none() && cached.local_path.is_some());
        let att_id = att.id.as_str();
        let att_mid = att.message_id.as_str();
        let local_path = cached
            .map_or(&att.local_path, |cached| &cached.local_path)
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());
        let size_bytes = cached.map_or(att.size_bytes, |cached| cached.size_bytes) as i64;
        let disposition = encode_attachment_disposition(att.disposition);
        sqlx::query(
            "INSERT OR REPLACE INTO attachments (id, message_id, filename, mime_type, disposition, content_id, content_location, size_bytes, local_path, provider_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(att_id)
        .bind(att_mid)
        .bind(&att.filename)
        .bind(&att.mime_type)
        .bind(disposition)
        .bind(&att.content_id)
        .bind(&att.content_location)
        .bind(size_bytes)
        .bind(local_path)
        .bind(&att.provider_id)
        .execute(&mut *conn)
        .await?;
    }

    crate::calendar::replace_calendar_invite_for_body_tx(
        conn,
        &body.message_id,
        body.metadata.calendar.as_ref(),
    )
    .await?;

    Ok(())
}

async fn cached_attachments_tx(
    conn: &mut sqlx::SqliteConnection,
    body: &MessageBody,
) -> Result<Vec<AttachmentMeta>, sqlx::Error> {
    if body.attachments.is_empty() {
        return Ok(Vec::new());
    }
    let mid = body.message_id.as_str();
    let stored = sqlx::query(
        "SELECT id, message_id, filename, mime_type, disposition, content_id, content_location,
                size_bytes, local_path, provider_id
         FROM attachments WHERE message_id = ? ORDER BY rowid",
    )
    .bind(&mid)
    .fetch_all(&mut *conn)
    .await?
    .iter()
    .map(attachment_meta_from_row)
    .collect::<Result<Vec<_>, _>>()?;
    if stored.len() != body.attachments.len()
        || stored
            .iter()
            .all(|attachment| attachment.local_path.is_none())
    {
        return Ok(Vec::new());
    }
    let stored_headers: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(metadata_json, '$.raw_headers') FROM bodies WHERE message_id = ?",
    )
    .bind(&mid)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let same_message = stored_headers == body.metadata.raw_headers
        && stored
            .iter()
            .zip(&body.attachments)
            .all(|(stored, incoming)| {
                (stored_headers.is_some() || stored.id == incoming.id)
                    && stored.filename == incoming.filename
                    && stored.mime_type == incoming.mime_type
                    && stored.disposition == incoming.disposition
                    && stored.content_id == incoming.content_id
            });
    Ok(if same_message { stored } else { Vec::new() })
}

fn encode_attachment_disposition(disposition: AttachmentDisposition) -> &'static str {
    match disposition {
        AttachmentDisposition::Attachment => "attachment",
        AttachmentDisposition::Inline => "inline",
        AttachmentDisposition::Unspecified => "unspecified",
    }
}

fn decode_attachment_disposition(value: &str) -> Result<AttachmentDisposition, sqlx::Error> {
    match value {
        "attachment" => Ok(AttachmentDisposition::Attachment),
        "inline" => Ok(AttachmentDisposition::Inline),
        "unspecified" => Ok(AttachmentDisposition::Unspecified),
        other => Err(sqlx::Error::Protocol(format!(
            "invalid attachment disposition: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::super::Store;
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use mxr_core::{
        AttachmentDisposition, AttachmentId, AttachmentMeta, CalendarAttendee, CalendarMetadata,
        CalendarPerson, MessageBody, MessageMetadata,
    };

    fn attachment(message_id: mxr_core::MessageId, provider_id: &str) -> AttachmentMeta {
        AttachmentMeta {
            id: AttachmentId::from_provider_id("test", provider_id),
            message_id,
            filename: format!("{provider_id}.txt"),
            mime_type: "text/plain".into(),
            disposition: AttachmentDisposition::Attachment,
            content_id: None,
            content_location: None,
            size_bytes: 10,
            local_path: None,
            provider_id: provider_id.into(),
        }
    }

    #[tokio::test]
    async fn a_resync_keeps_downloaded_files_of_the_same_message_only() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store.upsert_envelope(&envelope).await.unwrap();
        let synced = |headers: &str, provider_id: &str| {
            let mut part = attachment(envelope.id.clone(), provider_id);
            part.filename = "invoice.pdf".into();
            let mut body = body(envelope.id.clone(), vec![part]);
            body.metadata.raw_headers = Some(headers.into());
            body
        };
        let first = synced("Message-ID: <one@example.com>\r\n", "token-1");
        store.insert_body(&first).await.unwrap();
        let path = std::path::Path::new("/cache/invoice.pdf");
        store
            .set_attachment_cache(&envelope.id, &first.attachments[0].id, path, 25)
            .await
            .unwrap();

        let same = synced("Message-ID: <one@example.com>\r\n", "token-2");
        store.insert_body(&same).await.unwrap();
        let kept = store.get_body(&envelope.id).await.unwrap().unwrap();
        assert_eq!(kept.attachments[0].id, same.attachments[0].id);
        assert_eq!(kept.attachments[0].local_path.as_deref(), Some(path));
        assert_eq!(kept.attachments[0].size_bytes, 25);

        let reused = synced("Message-ID: <two@example.com>\r\n", "token-2");
        store.insert_body(&reused).await.unwrap();
        let replaced = store.get_body(&envelope.id).await.unwrap().unwrap();
        assert_eq!(replaced.attachments[0].local_path, None);
        assert_eq!(
            store
                .attachments_to_download(&account.id, &[], 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn body_writes_wait_for_another_process_instead_of_failing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mxr.db");
        let first = Store::new(&path).await.unwrap();
        let second = Store::new(&path).await.unwrap();
        let account = test_account();
        first.insert_account(&account).await.unwrap();
        let envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        first.upsert_envelope(&envelope).await.unwrap();
        let body = body(
            envelope.id.clone(),
            vec![attachment(envelope.id.clone(), "part")],
        );

        let write = |store: Store| {
            let body = body.clone();
            tokio::spawn(async move {
                for _ in 0..40 {
                    store.insert_body(&body).await?;
                }
                Ok::<_, sqlx::Error>(())
            })
        };
        let (one, two) = tokio::join!(write(first), write(second));
        one.unwrap().unwrap();
        two.unwrap().unwrap();
    }

    fn body(message_id: mxr_core::MessageId, attachments: Vec<AttachmentMeta>) -> MessageBody {
        MessageBody {
            message_id,
            text_plain: Some("body".into()),
            text_html: None,
            attachments,
            fetched_at: chrono::Utc::now(),
            metadata: MessageMetadata::default(),
        }
    }

    #[tokio::test]
    async fn cached_list_id_repair_preserves_body_attachments_and_unknown_metadata() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store.upsert_envelope(&envelope).await.unwrap();
        let cached = body(
            envelope.id.clone(),
            vec![attachment(envelope.id.clone(), "kept")],
        );
        store.insert_body(&cached).await.unwrap();
        sqlx::query("UPDATE bodies SET metadata_json = ? WHERE message_id = ?")
            .bind(r#"{"list_id":null,"raw_headers":"List-Id: Weekly <WEEKLY.EXAMPLE.ORG>\r\n","future_field":{"keep":true}}"#)
            .bind(envelope.id.as_str()).execute(store.writer()).await.unwrap();
        assert_eq!(store.backfill_message_list_ids().await.unwrap(), 1);
        assert_eq!(store.backfill_message_list_ids().await.unwrap(), 0);
        let restored = store.get_body(&envelope.id).await.unwrap().unwrap();
        assert_eq!(restored.text_plain, cached.text_plain);
        assert_eq!(
            serde_json::to_value(&restored.attachments).unwrap(),
            serde_json::to_value(&cached.attachments).unwrap()
        );
        assert_eq!(
            restored.metadata.list_id.as_deref(),
            Some("weekly.example.org")
        );
        let (json, indexed): (String, String) = sqlx::query_as("SELECT b.metadata_json, m.list_id FROM bodies b JOIN messages m ON m.id=b.message_id WHERE m.id=?")
            .bind(envelope.id.as_str()).fetch_one(store.reader()).await.unwrap();
        assert!(json.contains("future_field"));
        assert_eq!(indexed, "weekly.example.org");
    }

    #[tokio::test]
    async fn body_refresh_removes_attachments_no_longer_returned_by_provider() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store.upsert_envelope(&envelope).await.unwrap();

        store
            .insert_body(&body(
                envelope.id.clone(),
                vec![
                    attachment(envelope.id.clone(), "first"),
                    attachment(envelope.id.clone(), "removed"),
                ],
            ))
            .await
            .unwrap();

        store
            .insert_body(&body(
                envelope.id.clone(),
                vec![attachment(envelope.id.clone(), "first")],
            ))
            .await
            .unwrap();

        let refreshed = store.get_body(&envelope.id).await.unwrap().unwrap();
        let provider_ids = refreshed
            .attachments
            .iter()
            .map(|attachment| attachment.provider_id.as_str())
            .collect::<Vec<_>>();

        assert_eq!(provider_ids, vec!["first"]);
    }

    #[tokio::test]
    async fn insert_body_persists_calendar_invite_for_message() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store.upsert_envelope(&envelope).await.unwrap();

        let mut message_body = body(envelope.id.clone(), Vec::new());
        message_body.metadata.calendar = Some(CalendarMetadata {
            method: Some("REQUEST".into()),
            summary: Some("Planning meeting".into()),
            component_kind: Some("VEVENT".into()),
            uid: Some("planning-123@example.com".into()),
            sequence: Some(2),
            recurrence_id: None,
            dtstamp: Some("20240515T120000Z".into()),
            starts_at: Some("20240520T090000Z".into()),
            ends_at: Some("20240520T093000Z".into()),
            starts_at_utc: None,
            ends_at_utc: None,
            tzid: None,
            all_day: false,
            description: None,
            location: Some("Room 4".into()),
            status: None,
            rrule: None,
            organizer: Some(CalendarPerson {
                email: "alice@example.com".into(),
                name: Some("Alice Smith".into()),
                uri: Some("mailto:alice@example.com".into()),
            }),
            attendees: vec![CalendarAttendee {
                email: "bob@example.com".into(),
                name: Some("Bob Example".into()),
                uri: Some("mailto:bob@example.com".into()),
                partstat: Some("NEEDS-ACTION".into()),
                role: None,
                rsvp: Some(true),
            }],
            rsvp_requested: true,
            raw_ics: Some("BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n".into()),
            warnings: Vec::new(),
            viewer_partstat: None,
            viewer_attendee_email: None,
            is_update: false,
        });

        store.insert_body(&message_body).await.unwrap();

        let invite = store
            .get_calendar_invite_for_message(&envelope.id)
            .await
            .unwrap()
            .expect("calendar invite row");
        assert_eq!(invite.account_id, account.id);
        assert_eq!(invite.message_id, envelope.id);
        assert_eq!(invite.metadata.summary.as_deref(), Some("Planning meeting"));
        assert_eq!(
            invite.metadata.raw_ics.as_deref(),
            Some("BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n")
        );
        assert_eq!(invite.metadata.attendees[0].email, "bob@example.com");
    }
}
