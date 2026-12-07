use crate::{decode_id, decode_json, decode_timestamp, encode_json, trace_lookup, trace_query};
use mxr_core::id::*;
use mxr_core::types::*;
use sqlx::Row;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentDraftReceipt {
    pub draft_id: DraftId,
    pub account_id: AccountId,
    pub local_message_id: MessageId,
    pub provider_message_id: Option<String>,
    pub rfc2822_message_id: String,
    pub sent_at: chrono::DateTime<chrono::Utc>,
}

/// The four content columns a draft writes, derived from its `DraftContent`.
///
/// `body_markdown` is `NOT NULL` from the original schema, so an HTML draft
/// writes an empty string there rather than leaving it unset.
struct ContentColumns {
    kind: &'static str,
    body_markdown: String,
    body_html: Option<String>,
    body_text: Option<String>,
}

fn encode_content(content: &DraftContent) -> ContentColumns {
    match content {
        DraftContent::Markdown { source } => ContentColumns {
            kind: "markdown",
            body_markdown: source.clone(),
            body_html: None,
            body_text: None,
        },
        DraftContent::Html { html, text } => ContentColumns {
            kind: "html",
            body_markdown: String::new(),
            body_html: Some(html.clone()),
            body_text: text.clone(),
        },
    }
}

/// Rebuild a `DraftContent` from its columns.
///
/// Rows written before migration 049 have `content_kind = 'markdown'` from the
/// column default and decode to `Markdown` on their existing `body_markdown` —
/// which is why no row needed rewriting.
fn decode_content(row: &sqlx::sqlite::SqliteRow) -> DraftContent {
    let kind: String = row.get("content_kind");
    let body_html: Option<String> = row.get("body_html");

    match (kind.as_str(), body_html) {
        ("html", Some(html)) => DraftContent::Html {
            html,
            text: row.get("body_text"),
        },
        _ => DraftContent::Markdown {
            source: row.get("body_markdown"),
        },
    }
}

fn draft_insert<'a>(
    draft: &'a Draft,
    ignore: bool,
    sync_state: DraftSyncState,
    message_id_header: Option<&'a str>,
) -> Result<sqlx::query::Query<'a, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>, sqlx::Error> {
    let id = draft.id.as_str();
    let account_id = draft.account_id.as_str();
    let to_addrs = encode_json(&draft.to)?;
    let cc_addrs = encode_json(&draft.cc)?;
    let bcc_addrs = encode_json(&draft.bcc)?;
    let attachments = encode_json(&draft.attachments)?;
    let managed_attachments = encode_json(&draft.managed_attachments)?;
    let inline_assets = encode_json(&draft.inline_assets)?;
    let content = encode_content(&draft.content);
    let from_addr = draft.from.as_ref().map(encode_json).transpose()?;
    let in_reply_to = draft.reply_headers.as_ref().map(encode_json).transpose()?;
    let intent = draft.intent.as_db_str();
    let inline_calendar_reply_json = draft
        .inline_calendar_reply
        .as_ref()
        .map(encode_json)
        .transpose()?;
    let created_at = draft.created_at.timestamp();
    let updated_at = draft.updated_at.timestamp();

    Ok(sqlx::query(
            if ignore { "INSERT OR IGNORE INTO drafts (id, account_id, from_addr, in_reply_to, intent, to_addrs, cc_addrs, bcc_addrs, subject, body_markdown, body_html, body_text, content_kind, attachments, managed_attachments, inline_assets, inline_calendar_reply_json, created_at, updated_at, sync_state, message_id_header)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)" } else { "INSERT INTO drafts (id, account_id, from_addr, in_reply_to, intent, to_addrs, cc_addrs, bcc_addrs, subject, body_markdown, body_html, body_text, content_kind, attachments, managed_attachments, inline_assets, inline_calendar_reply_json, created_at, updated_at, sync_state, message_id_header)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)" },
        )
        .bind(id)
        .bind(account_id)
        .bind(from_addr)
        .bind(in_reply_to)
        .bind(intent)
        .bind(to_addrs)
        .bind(cc_addrs)
        .bind(bcc_addrs)
        .bind(&draft.subject)
        .bind(content.body_markdown)
        .bind(content.body_html)
        .bind(content.body_text)
        .bind(content.kind)
        .bind(attachments)
        .bind(managed_attachments)
        .bind(inline_assets)
        .bind(inline_calendar_reply_json)
        .bind(created_at)
        .bind(updated_at)
        .bind(sync_state.as_db_str())
        .bind(message_id_header))
}

impl super::Store {
    pub async fn insert_draft(&self, draft: &Draft) -> Result<(), sqlx::Error> {
        draft_insert(draft, false, DraftSyncState::LocalOnly, None)?
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn insert_draft_with_sync(
        &self,
        draft: &Draft,
        queue_sync: bool,
        message_id_header: Option<&str>,
    ) -> Result<(), sqlx::Error> {
        let sync_state = if queue_sync {
            DraftSyncState::Syncing
        } else {
            DraftSyncState::LocalOnly
        };
        draft_insert(draft, false, sync_state, message_id_header)?
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn insert_draft_if_absent(&self, draft: &Draft) -> Result<(), sqlx::Error> {
        draft_insert(draft, true, DraftSyncState::LocalOnly, None)?
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// Publish newly reviewed content and its original-owner linkage together.
    pub async fn publish_recovered_draft(
        &self,
        original: &DraftId,
        draft: &Draft,
    ) -> Result<Draft, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        draft_insert(draft, false, DraftSyncState::LocalOnly, None)?
            .execute(&mut *tx)
            .await?;
        let linked = sqlx::query("UPDATE restored_draft_holds SET prepared_draft_id=? WHERE draft_id=? AND prepared_draft_id IS NULL")
            .bind(draft.id.as_str()).bind(original.as_str()).execute(&mut *tx).await?;
        if linked.rows_affected() != 1 {
            return Err(sqlx::Error::Protocol(
                "Recovered draft publication lost its original hold".into(),
            ));
        }
        tx.commit().await?;
        self.get_draft(&draft.id)
            .await?
            .ok_or(sqlx::Error::RowNotFound)
    }

    pub async fn get_draft(&self, id: &DraftId) -> Result<Option<Draft>, sqlx::Error> {
        let id_str = id.as_str();
        let started_at = std::time::Instant::now();
        let row = sqlx::query(
            r#"SELECT id, account_id, from_addr, in_reply_to, intent,
                      to_addrs, cc_addrs, bcc_addrs, subject, body_markdown,
                      body_html, body_text, content_kind,
                      attachments, managed_attachments, inline_assets, inline_calendar_reply_json,
                      created_at, updated_at, revision
               FROM drafts WHERE id = ?"#,
        )
        .bind(id_str)
        .fetch_optional(self.reader())
        .await?;
        trace_lookup("draft.get_draft", started_at, row.is_some());

        row.map(|r| {
            Ok(Draft {
                revision: Some(r.get("revision")),
                id: decode_id(&r.get::<String, _>("id"))?,
                account_id: decode_id(&r.get::<String, _>("account_id"))?,
                from: r
                    .get::<Option<String>, _>("from_addr")
                    .as_deref()
                    .map(decode_json)
                    .transpose()?,
                reply_headers: parse_reply_headers(r.get::<Option<String>, _>("in_reply_to")),
                intent: DraftIntent::from_db_str(&r.get::<String, _>("intent")),
                to: decode_json(&r.get::<String, _>("to_addrs"))?,
                cc: decode_json(&r.get::<String, _>("cc_addrs"))?,
                bcc: decode_json(&r.get::<String, _>("bcc_addrs"))?,
                subject: r.get::<String, _>("subject"),
                content: decode_content(&r),
                managed_attachments: decode_json(&r.get::<String, _>("managed_attachments"))?,
                attachments: decode_json(&r.get::<String, _>("attachments"))?,
                inline_assets: decode_json(&r.get::<String, _>("inline_assets"))?,
                inline_calendar_reply: r
                    .get::<Option<String>, _>("inline_calendar_reply_json")
                    .as_deref()
                    .map(decode_json)
                    .transpose()?,
                created_at: decode_timestamp(r.get::<i64, _>("created_at"))?,
                updated_at: decode_timestamp(r.get::<i64, _>("updated_at"))?,
            })
        })
        .transpose()
    }

    /// Update an existing draft in place, preserving `created_at`. Only rows
    /// still in `'draft'` status are editable — a draft mid-send (`'sending'`)
    /// or already `'sent'` is left untouched. Returns `true` when a row was
    /// updated, `false` when no editable draft with this id exists (caller
    /// distinguishes "not found" from "not editable" via `get_draft`).
    pub async fn update_draft(&self, draft: &Draft) -> Result<bool, sqlx::Error> {
        Ok(self
            .update_draft_with_sync(draft, false, None)
            .await?
            .is_some())
    }

    pub async fn update_draft_with_sync(
        &self,
        draft: &Draft,
        queue_sync: bool,
        message_id_header: Option<&str>,
    ) -> Result<Option<DraftSyncState>, sqlx::Error> {
        let id = draft.id.as_str();
        let account_id = draft.account_id.as_str();
        let to_addrs = encode_json(&draft.to)?;
        let cc_addrs = encode_json(&draft.cc)?;
        let bcc_addrs = encode_json(&draft.bcc)?;
        let attachments = encode_json(&draft.attachments)?;
        let managed_attachments = encode_json(&draft.managed_attachments)?;
        let inline_assets = encode_json(&draft.inline_assets)?;
        let content = encode_content(&draft.content);
        let from_addr = draft.from.as_ref().map(encode_json).transpose()?;
        let in_reply_to = draft.reply_headers.as_ref().map(encode_json).transpose()?;
        let intent = draft.intent.as_db_str();
        let inline_calendar_reply_json = draft
            .inline_calendar_reply
            .as_ref()
            .map(encode_json)
            .transpose()?;
        let updated_at = draft.updated_at.timestamp();
        let queue_flag = i32::from(queue_sync);

        let row: Option<(String,)> = sqlx::query_as(
            "UPDATE drafts
                SET account_id = ?, from_addr = ?, in_reply_to = ?, intent = ?,
                    to_addrs = ?, cc_addrs = ?, bcc_addrs = ?, subject = ?,
                    body_markdown = ?, body_html = ?, body_text = ?, content_kind = ?,
                    attachments = ?, managed_attachments = ?, inline_assets = ?, inline_calendar_reply_json = ?,
                    updated_at = ?, revision = revision + 1,
                    sync_state = CASE WHEN ? = 1 AND sync_state != 'conflicted' THEN 'syncing' ELSE sync_state END,
                    sync_error = CASE WHEN ? = 1 AND sync_state != 'conflicted' THEN NULL ELSE sync_error END,
                    message_id_header = COALESCE(message_id_header, ?)
              WHERE id = ? AND status = 'draft' AND revision = ?
              RETURNING sync_state",
        )
        .bind(account_id)
        .bind(from_addr)
        .bind(in_reply_to)
        .bind(intent)
        .bind(to_addrs)
        .bind(cc_addrs)
        .bind(bcc_addrs)
        .bind(&draft.subject)
        .bind(&content.body_markdown)
        .bind(&content.body_html)
        .bind(&content.body_text)
        .bind(content.kind)
        .bind(attachments)
        .bind(managed_attachments)
        .bind(inline_assets)
        .bind(inline_calendar_reply_json)
        .bind(updated_at)
        .bind(queue_flag)
        .bind(queue_flag)
        .bind(message_id_header)
        .bind(id)
        .bind(draft.revision)
        .fetch_optional(self.writer())
        .await?;

        Ok(row.map(|(sync_state,)| DraftSyncState::from_db_str(&sync_state)))
    }

    pub async fn list_drafts(&self, account_id: &AccountId) -> Result<Vec<Draft>, sqlx::Error> {
        let aid = account_id.as_str();
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(
            r#"SELECT id, account_id, from_addr, in_reply_to, intent,
                      to_addrs, cc_addrs, bcc_addrs, subject, body_markdown,
                      body_html, body_text, content_kind,
                      attachments, managed_attachments, inline_assets, inline_calendar_reply_json,
                      created_at, updated_at, revision
               FROM drafts WHERE account_id = ? ORDER BY updated_at DESC"#,
        )
        .bind(aid)
        .fetch_all(self.reader())
        .await?;
        trace_query("draft.list_drafts", started_at, rows.len());

        rows.into_iter()
            .map(|r| {
                Ok(Draft {
                    revision: Some(r.get("revision")),
                    id: decode_id(&r.get::<String, _>("id"))?,
                    account_id: decode_id(&r.get::<String, _>("account_id"))?,
                    from: r
                        .get::<Option<String>, _>("from_addr")
                        .as_deref()
                        .map(decode_json)
                        .transpose()?,
                    reply_headers: parse_reply_headers(r.get::<Option<String>, _>("in_reply_to")),
                    intent: DraftIntent::from_db_str(&r.get::<String, _>("intent")),
                    to: decode_json(&r.get::<String, _>("to_addrs"))?,
                    cc: decode_json(&r.get::<String, _>("cc_addrs"))?,
                    bcc: decode_json(&r.get::<String, _>("bcc_addrs"))?,
                    subject: r.get::<String, _>("subject"),
                    content: decode_content(&r),
                    managed_attachments: decode_json(&r.get::<String, _>("managed_attachments"))?,
                    attachments: decode_json(&r.get::<String, _>("attachments"))?,
                    inline_assets: decode_json(&r.get::<String, _>("inline_assets"))?,
                    inline_calendar_reply: r
                        .get::<Option<String>, _>("inline_calendar_reply_json")
                        .as_deref()
                        .map(decode_json)
                        .transpose()?,
                    created_at: decode_timestamp(r.get::<i64, _>("created_at"))?,
                    updated_at: decode_timestamp(r.get::<i64, _>("updated_at"))?,
                })
            })
            .collect()
    }

    pub async fn delete_draft_at_revision(
        &self,
        id: &DraftId,
        revision: i64,
    ) -> Result<bool, sqlx::Error> {
        let result =
            sqlx::query("DELETE FROM drafts WHERE id = ? AND revision = ? AND status = 'draft'")
                .bind(id.as_str())
                .bind(revision)
                .execute(self.writer())
                .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn delete_draft(&self, id: &DraftId) -> Result<(), sqlx::Error> {
        let id_str = id.as_str();
        sqlx::query!("DELETE FROM drafts WHERE id = ?", id_str)
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// Return the stable provider draft resource ID linked to a local draft.
    pub async fn get_provider_draft_id(&self, id: &DraftId) -> Result<Option<String>, sqlx::Error> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT provider_draft_id FROM drafts WHERE id = ?")
                .bind(id.as_str())
                .fetch_optional(self.reader())
                .await?;
        Ok(row.and_then(|(provider_draft_id,)| provider_draft_id))
    }

    pub async fn get_provider_draft_link(
        &self,
        id: &DraftId,
    ) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT provider_draft_id, provider_draft_revision FROM drafts WHERE id = ?",
        )
        .bind(id.as_str())
        .fetch_optional(self.reader())
        .await?;
        Ok(row.and_then(|(provider_draft_id, revision)| {
            provider_draft_id.map(|provider_draft_id| (provider_draft_id, revision))
        }))
    }

    /// Link a canonical local draft to its stable provider resource and
    /// current opaque revision. Returns false when no local row exists.
    pub async fn set_provider_draft_link(
        &self,
        id: &DraftId,
        provider_draft_id: &str,
        revision: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE drafts
                SET provider_draft_id = ?,
                    provider_draft_revision = ?,
                    sync_state = 'synced',
                    synced_local_revision = revision,
                    sync_error = NULL
              WHERE id = ?",
        )
        .bind(provider_draft_id)
        .bind(revision)
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn set_provider_draft_revision(
        &self,
        id: &DraftId,
        revision: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE drafts SET provider_draft_revision = ? WHERE id = ?")
            .bind(revision)
            .bind(id.as_str())
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// Overwrite a draft's reply headers in place. Used to cache the
    /// provider-native thread id after a push so later pushes and sends do not
    /// have to resolve it again. Editable rows only, like `update_draft`.
    pub async fn set_draft_reply_headers(
        &self,
        id: &DraftId,
        headers: &ReplyHeaders,
        revision: i64,
    ) -> Result<bool, sqlx::Error> {
        let encoded = encode_json(headers)?;
        let result = sqlx::query(
            "UPDATE drafts SET in_reply_to = ? WHERE id = ? AND status = 'draft' AND revision = ?",
        )
        .bind(encoded)
        .bind(id.as_str())
        .bind(revision)
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Clear a stale link after the provider reports that the remote draft no
    /// longer exists. A subsequent push may then create and link a new draft.
    pub async fn clear_provider_draft_id(&self, id: &DraftId) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE drafts SET provider_draft_id = NULL, provider_draft_revision = NULL WHERE id = ?",
        )
            .bind(id.as_str())
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// List linked local/provider draft IDs for one account. Provider-only and
    /// local-only drafts are intentionally absent.
    pub async fn list_provider_draft_links(
        &self,
        account_id: &AccountId,
    ) -> Result<Vec<(DraftId, String, Option<String>)>, sqlx::Error> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, provider_draft_id, provider_draft_revision FROM drafts \
             WHERE account_id = ? AND provider_draft_id IS NOT NULL",
        )
        .bind(account_id.as_str())
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(id, provider_draft_id, revision)| {
                Ok((decode_id(&id)?, provider_draft_id, revision))
            })
            .collect()
    }

    /// Read the current send-pipeline status for a draft.
    pub async fn get_draft_status(&self, id: &DraftId) -> Result<Option<DraftStatus>, sqlx::Error> {
        let id_str = id.as_str();
        let row = sqlx::query!(
            r#"SELECT status as "status!" FROM drafts WHERE id = ?"#,
            id_str,
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.and_then(|r| DraftStatus::from_db_str(&r.status)))
    }

    /// Read the persisted RFC 5322 Message-ID header for a draft, if any.
    pub async fn get_draft_message_id_header(
        &self,
        id: &DraftId,
    ) -> Result<Option<String>, sqlx::Error> {
        let id_str = id.as_str();
        let row = sqlx::query!(
            r#"SELECT message_id_header FROM drafts WHERE id = ?"#,
            id_str,
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.and_then(|r| r.message_id_header))
    }

    /// Persist the RFC 5322 Message-ID header on the draft. Idempotent.
    pub async fn set_draft_message_id_header(
        &self,
        id: &DraftId,
        header: &str,
    ) -> Result<(), sqlx::Error> {
        let id_str = id.as_str();
        sqlx::query!(
            "UPDATE drafts SET message_id_header = ? WHERE id = ?",
            header,
            id_str,
        )
        .execute(self.writer())
        .await?;
        Ok(())
    }

    /// Atomically transition a draft's status from `expected` to `new`.
    /// Returns Ok(true) if the transition happened; Ok(false) if the row's
    /// current status didn't match (or the draft is missing).
    pub async fn cas_draft_status(
        &self,
        id: &DraftId,
        expected: DraftStatus,
        new: DraftStatus,
    ) -> Result<bool, sqlx::Error> {
        let id_str = id.as_str();
        let expected_str = expected.as_db_str();
        let new_str = new.as_db_str();
        let now = chrono::Utc::now().timestamp();
        let result = sqlx::query!(
            "UPDATE drafts SET status = ?, status_updated_at = ? WHERE id = ? AND status = ?",
            new_str,
            now,
            id_str,
            expected_str,
        )
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Unconditionally update a draft's status. Used by error-recovery paths
    /// that need to revert `Sending` → `Draft` after a send failure.
    pub async fn update_draft_status(
        &self,
        id: &DraftId,
        status: DraftStatus,
    ) -> Result<(), sqlx::Error> {
        let id_str = id.as_str();
        let status_str = status.as_db_str();
        let now = chrono::Utc::now().timestamp();
        sqlx::query!(
            "UPDATE drafts SET status = ?, status_updated_at = ? WHERE id = ?",
            status_str,
            now,
            id_str,
        )
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn record_sent_draft_receipt(
        &self,
        draft_id: &DraftId,
        account_id: &AccountId,
        local_message_id: &MessageId,
        provider_message_id: Option<&str>,
        rfc2822_message_id: &str,
        sent_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR IGNORE INTO sent_draft_receipts
             (draft_id, account_id, local_message_id, provider_message_id, rfc2822_message_id, sent_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(draft_id.as_str())
        .bind(account_id.as_str())
        .bind(local_message_id.as_str())
        .bind(provider_message_id)
        .bind(rfc2822_message_id)
        .bind(sent_at.timestamp())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn get_sent_draft_receipt(
        &self,
        draft_id: &DraftId,
    ) -> Result<Option<SentDraftReceipt>, sqlx::Error> {
        let row = sqlx::query(
            r#"SELECT draft_id, account_id, local_message_id,
                      provider_message_id, rfc2822_message_id, sent_at
               FROM sent_draft_receipts
               WHERE draft_id = ?"#,
        )
        .bind(draft_id.as_str())
        .fetch_optional(self.reader())
        .await?;

        row.map(|r| {
            Ok(SentDraftReceipt {
                draft_id: decode_id(&r.get::<String, _>("draft_id"))?,
                account_id: decode_id(&r.get::<String, _>("account_id"))?,
                local_message_id: decode_id(&r.get::<String, _>("local_message_id"))?,
                provider_message_id: r.get::<Option<String>, _>("provider_message_id"),
                rfc2822_message_id: r.get::<String, _>("rfc2822_message_id"),
                sent_at: decode_timestamp(r.get::<i64, _>("sent_at"))?,
            })
        })
        .transpose()
    }
}

fn parse_reply_headers(raw: Option<String>) -> Option<ReplyHeaders> {
    let raw = raw?;
    serde_json::from_str(&raw).ok().or_else(|| {
        if raw.trim().is_empty() {
            None
        } else {
            Some(ReplyHeaders {
                in_reply_to: raw,
                references: Vec::new(),
                thread_id: None,
            })
        }
    })
}
