use crate::{
    decode_id, decode_optional_timestamp, decode_timestamp, encode_json, trace_query, Store,
};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::MessageFlags;
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImportanceLevel {
    Low,
    Normal,
    Important,
    Urgent,
}

impl ImportanceLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::Important => "important",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "urgent" => Some(Self::Urgent),
            "important" => Some(Self::Important),
            "normal" => Some(Self::Normal),
            "low" => Some(Self::Low),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageImportance {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub policy_version: String,
    pub input_fingerprint: String,
    pub level: ImportanceLevel,
    pub breakthrough: bool,
    pub reason: String,
    pub source: String,
    pub model: Option<String>,
    pub dismissed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ImportanceCandidate {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub date: DateTime<Utc>,
    pub from_name: Option<String>,
    pub from_email: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub subject: String,
    pub snippet: String,
    pub unread: bool,
    pub home: Option<String>,
    pub not_sure: bool,
    pub owner_sent_to: i64,
    pub sender_inbound: i64,
    pub has_body: bool,
    pub text_plain: Option<String>,
    pub text_html: Option<String>,
    pub existing_source: Option<String>,
    pub existing_fingerprint: Option<String>,
    pub existing_breakthrough: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveBreakthrough {
    pub importance: MessageImportance,
    pub sender_email: String,
    pub sender_name: Option<String>,
    pub subject: String,
    pub date: DateTime<Utc>,
    pub home: String,
    pub unread: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnaccountedInboxSummary {
    pub unread_count: u32,
    pub inbox_unread_total: u32,
    pub sample_senders: Vec<String>,
    pub sample_subjects: Vec<String>,
}

fn hidden_inbound_flags() -> i64 {
    i64::from(
        (MessageFlags::SENT | MessageFlags::TRASH | MessageFlags::SPAM | MessageFlags::DRAFT)
            .bits(),
    )
}

fn hidden_outbound_flags() -> i64 {
    i64::from((MessageFlags::TRASH | MessageFlags::SPAM | MessageFlags::DRAFT).bits())
}

fn read_flag() -> i64 {
    i64::from(MessageFlags::READ.bits())
}

fn account_ids_json(accounts: &[AccountId]) -> Result<String, sqlx::Error> {
    encode_json(&accounts.iter().map(AccountId::as_str).collect::<Vec<_>>())
}

fn ids_json(ids: &[MessageId]) -> Result<String, sqlx::Error> {
    encode_json(&ids.iter().map(MessageId::as_str).collect::<Vec<_>>())
}

fn thread_ids_json(ids: &[ThreadId]) -> Result<String, sqlx::Error> {
    encode_json(&ids.iter().map(ThreadId::as_str).collect::<Vec<_>>())
}

fn decode_importance(row: &sqlx::sqlite::SqliteRow) -> Result<MessageImportance, sqlx::Error> {
    let raw_level: String = row.try_get("level")?;
    let level = ImportanceLevel::parse(&raw_level).unwrap_or(ImportanceLevel::Normal);
    Ok(MessageImportance {
        message_id: decode_id(row.try_get::<&str, _>("message_id")?)?,
        account_id: decode_id(row.try_get::<&str, _>("account_id")?)?,
        thread_id: decode_id(row.try_get::<&str, _>("thread_id")?)?,
        policy_version: row.try_get("policy_version")?,
        input_fingerprint: row.try_get("input_fingerprint")?,
        level,
        breakthrough: row.try_get::<i64, _>("breakthrough")? != 0,
        reason: row.try_get("reason")?,
        source: row.try_get("source")?,
        model: row.try_get("model")?,
        dismissed_at: decode_optional_timestamp(row.try_get("dismissed_at")?)?,
        created_at: decode_timestamp(row.try_get("created_at")?)?,
        updated_at: decode_timestamp(row.try_get("updated_at")?)?,
    })
}

impl Store {
    pub async fn list_importance_candidates(
        &self,
        account: &AccountId,
        since: DateTime<Utc>,
        policy_version: &str,
        llm_active: bool,
        limit: u32,
        before: Option<(i64, &MessageId)>,
    ) -> Result<Vec<ImportanceCandidate>, sqlx::Error> {
        let started_at = Instant::now();
        let sql = format!(
            "SELECT m.id, m.account_id, m.thread_id, m.date, m.from_name, m.from_email,
                    m.to_addrs, m.cc_addrs, m.subject, m.snippet, m.flags,
                    json_extract(a.assessment_json, '$.home') AS home,
                    CASE WHEN json_extract(a.assessment_json, '$.not_sure') IS NOT NULL THEN 1 ELSE 0 END AS not_sure,
                    COALESCE(c.total_outbound, 0) AS owner_sent_to,
                    COALESCE(c.total_inbound, 0) AS sender_inbound,
                    CASE WHEN b.message_id IS NOT NULL THEN 1 ELSE 0 END AS has_body,
                    substr(b.text_plain, 1, 8192) AS text_plain,
                    CASE
                        WHEN b.text_plain IS NULL OR trim(b.text_plain) = ''
                            THEN substr(b.text_html, 1, 32768)
                        ELSE NULL
                    END AS text_html,
                    mi.source AS existing_source,
                    mi.input_fingerprint AS existing_fingerprint,
                    COALESCE(mi.breakthrough, 0) AS existing_breakthrough
             FROM labels l
             CROSS JOIN message_labels ml ON ml.label_id = l.id
             CROSS JOIN messages m ON m.id = ml.message_id
             LEFT JOIN bodies b ON b.message_id = m.id
             LEFT JOIN mail_assessments a
               ON a.message_id = m.id
              AND a.account_id = m.account_id
              AND a.policy_version = '{classifier_policy}'
             LEFT JOIN contacts c
               ON c.account_id = m.account_id
              AND c.email = lower(m.from_email)
             LEFT JOIN message_importance mi
               ON mi.message_id = m.id
             WHERE l.account_id = ?1
               AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
               AND m.account_id = ?1
               AND m.direction != 'outbound'
               AND m.date >= ?2
               AND (m.flags & ?3) = 0
               AND NOT EXISTS (SELECT 1 FROM snoozed s WHERE s.message_id = m.id)
               AND NOT EXISTS (
                   SELECT 1 FROM screener_decisions sd
                   WHERE sd.account_id = m.account_id
                     AND sd.sender_email = lower(m.from_email)
                     AND sd.disposition = 'deny'
               )
               AND (
                   mi.message_id IS NULL
                   OR mi.policy_version != ?4
                   OR (?5 = 1 AND mi.source != 'model' AND mi.input_fingerprint NOT LIKE '%:llm:%')
                   OR (b.message_id IS NOT NULL AND mi.input_fingerprint LIKE '%:nobod%')
               )
               AND (?6 IS NULL OR m.date < ?6 OR (m.date = ?6 AND m.id < ?7))
             ORDER BY m.date DESC, m.id DESC
             LIMIT ?8",
            classifier_policy = mxr_core::assessment::CLASSIFIER_POLICY_VERSION
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account.as_str())
            .bind(since.timestamp())
            .bind(hidden_inbound_flags())
            .bind(policy_version)
            .bind(i64::from(llm_active))
            .bind(before.map(|(date, _)| date))
            .bind(before.map(|(_, id)| id.as_str()))
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let flags = MessageFlags::from_bits_truncate(row.try_get::<i64, _>("flags")? as u32);
            out.push(ImportanceCandidate {
                message_id: decode_id(row.try_get::<&str, _>("id")?)?,
                account_id: decode_id(row.try_get::<&str, _>("account_id")?)?,
                thread_id: decode_id(row.try_get::<&str, _>("thread_id")?)?,
                date: decode_timestamp(row.try_get("date")?)?,
                from_name: row.try_get("from_name")?,
                from_email: row.try_get("from_email")?,
                to_addrs: row.try_get("to_addrs")?,
                cc_addrs: row.try_get("cc_addrs")?,
                subject: row.try_get("subject")?,
                snippet: row.try_get("snippet")?,
                unread: !flags.contains(MessageFlags::READ),
                home: row.try_get("home")?,
                not_sure: row.try_get::<i64, _>("not_sure")? != 0,
                owner_sent_to: row.try_get("owner_sent_to")?,
                sender_inbound: row.try_get("sender_inbound")?,
                has_body: row.try_get::<i64, _>("has_body")? != 0,
                text_plain: row.try_get("text_plain")?,
                text_html: row.try_get("text_html")?,
                existing_source: row.try_get("existing_source")?,
                existing_fingerprint: row.try_get("existing_fingerprint")?,
                existing_breakthrough: row.try_get::<i64, _>("existing_breakthrough")? != 0,
            });
        }
        trace_query("importance.candidates", started_at, out.len());
        Ok(out)
    }

    pub async fn upsert_message_importance(
        &self,
        record: &MessageImportance,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO message_importance (
                message_id, account_id, thread_id, policy_version, input_fingerprint,
                level, breakthrough, reason, source, model, dismissed_at, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(message_id) DO UPDATE SET
                policy_version = excluded.policy_version,
                input_fingerprint = excluded.input_fingerprint,
                level = excluded.level,
                breakthrough = excluded.breakthrough,
                reason = excluded.reason,
                source = excluded.source,
                model = excluded.model,
                updated_at = excluded.updated_at",
        )
        .bind(record.message_id.as_str())
        .bind(record.account_id.as_str())
        .bind(record.thread_id.as_str())
        .bind(&record.policy_version)
        .bind(&record.input_fingerprint)
        .bind(record.level.as_str())
        .bind(i64::from(record.breakthrough))
        .bind(&record.reason)
        .bind(&record.source)
        .bind(&record.model)
        .bind(record.dismissed_at.map(|dt| dt.timestamp()))
        .bind(record.created_at.timestamp())
        .bind(record.updated_at.timestamp())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn importance_for_messages(
        &self,
        ids: &[MessageId],
    ) -> Result<HashMap<MessageId, MessageImportance>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let started_at = Instant::now();
        let rows = sqlx::query(
            "SELECT message_id, account_id, thread_id, policy_version, input_fingerprint,
                    level, breakthrough, reason, source, model, dismissed_at, created_at, updated_at
             FROM message_importance
             WHERE message_id IN (SELECT value FROM json_each(?1))",
        )
        .bind(ids_json(ids)?)
        .fetch_all(self.reader())
        .await?;
        let mut out = HashMap::with_capacity(rows.len());
        for row in rows {
            let item = decode_importance(&row)?;
            out.insert(item.message_id.clone(), item);
        }
        trace_query("importance.for_messages", started_at, out.len());
        Ok(out)
    }

    pub async fn list_active_breakthroughs(
        &self,
        accounts: &[AccountId],
        since: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<ActiveBreakthrough>, sqlx::Error> {
        if accounts.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let started_at = Instant::now();
        let sql = format!(
            "WITH ranked AS (
                SELECT mi.message_id, mi.account_id, m.thread_id AS thread_id, mi.policy_version,
                       mi.input_fingerprint, mi.level, mi.breakthrough, mi.reason,
                       mi.source, mi.model, mi.dismissed_at, mi.created_at, mi.updated_at,
                       m.from_email, m.from_name, m.subject, m.date, m.flags,
                       COALESCE(json_extract(a.assessment_json, '$.home'), 'updates') AS home,
                       ROW_NUMBER() OVER (
                           PARTITION BY m.thread_id
                           ORDER BY CASE WHEN (m.flags & ?6) = 0 THEN 0 ELSE 1 END,
                                    CASE mi.level WHEN 'urgent' THEN 0 ELSE 1 END,
                                    m.date DESC,
                                    m.id DESC
                       ) AS rn
                FROM message_importance mi
                JOIN messages m ON m.id = mi.message_id
                JOIN message_labels ml ON ml.message_id = m.id
                JOIN labels l ON l.id = ml.label_id AND l.account_id = m.account_id AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
                LEFT JOIN mail_assessments a
                  ON a.message_id = m.id
                 AND a.account_id = m.account_id
                 AND a.policy_version = '{classifier_policy}'
                WHERE mi.account_id IN (SELECT value FROM json_each(?1))
                  AND mi.breakthrough = 1
                  AND mi.dismissed_at IS NULL
                  AND m.date >= ?2
                  AND (m.flags & ?3) = 0
                  AND NOT EXISTS (SELECT 1 FROM snoozed s WHERE s.message_id = m.id)
                  AND NOT EXISTS (
                      SELECT 1 FROM screener_decisions sd
                      WHERE sd.account_id = m.account_id
                        AND sd.sender_email = lower(m.from_email)
                        AND sd.disposition = 'deny'
                  )
                  AND NOT EXISTS (
                      SELECT 1 FROM messages r
                      WHERE r.thread_id = m.thread_id
                        AND r.account_id = m.account_id
                        AND r.direction = 'outbound'
                        AND r.date > m.date
                        AND (r.flags & ?5) = 0
                  )
             )
             SELECT message_id, account_id, thread_id, policy_version,
                    input_fingerprint, level, breakthrough, reason,
                    source, model, dismissed_at, created_at, updated_at,
                    from_email, from_name, subject, date, flags, home
             FROM ranked
             WHERE rn = 1
             ORDER BY CASE WHEN (flags & ?6) = 0 THEN 0 ELSE 1 END,
                      CASE level WHEN 'urgent' THEN 0 ELSE 1 END,
                      date DESC,
                      message_id DESC
             LIMIT ?4",
            classifier_policy = mxr_core::assessment::CLASSIFIER_POLICY_VERSION
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_ids_json(accounts)?)
            .bind(since.timestamp())
            .bind(hidden_inbound_flags())
            .bind(i64::from(limit))
            .bind(hidden_outbound_flags())
            .bind(read_flag())
            .fetch_all(self.reader())
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        let mut seen_threads = HashSet::new();
        for row in rows {
            let importance = decode_importance(&row)?;
            if !seen_threads.insert(importance.thread_id.clone()) {
                continue;
            }
            let flags = MessageFlags::from_bits_truncate(row.try_get::<i64, _>("flags")? as u32);
            let from_name: Option<String> = row.try_get("from_name")?;
            out.push(ActiveBreakthrough {
                importance,
                sender_email: row.try_get("from_email")?,
                sender_name: from_name.filter(|name| !name.trim().is_empty()),
                subject: row.try_get("subject")?,
                date: decode_timestamp(row.try_get("date")?)?,
                home: row.try_get("home")?,
                unread: !flags.contains(MessageFlags::READ),
            });
        }
        trace_query("importance.active_breakthroughs", started_at, out.len());
        Ok(out)
    }

    pub async fn dismiss_importance_for_threads(
        &self,
        thread_ids: &[ThreadId],
        now: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        if thread_ids.is_empty() {
            return Ok(0);
        }
        let result = sqlx::query(
            "UPDATE message_importance
             SET dismissed_at = ?2, updated_at = ?2
             WHERE (
                 thread_id IN (SELECT value FROM json_each(?1))
                 OR message_id IN (
                     SELECT id FROM messages
                     WHERE thread_id IN (SELECT value FROM json_each(?1))
                 )
             )
               AND dismissed_at IS NULL",
        )
        .bind(thread_ids_json(thread_ids)?)
        .bind(now.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn dismiss_importance_for_messages(
        &self,
        message_ids: &[MessageId],
        now: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(0);
        }
        let result = sqlx::query(
            "UPDATE message_importance
             SET dismissed_at = ?2, updated_at = ?2
             WHERE message_id IN (SELECT value FROM json_each(?1))
               AND dismissed_at IS NULL",
        )
        .bind(ids_json(message_ids)?)
        .bind(now.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn count_active_breakthroughs(
        &self,
        accounts: &[AccountId],
        since: DateTime<Utc>,
        excluded_threads: &HashSet<ThreadId>,
    ) -> Result<u32, sqlx::Error> {
        if accounts.is_empty() {
            return Ok(0);
        }
        let excluded: Vec<ThreadId> = excluded_threads.iter().cloned().collect();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT m.thread_id)
             FROM message_importance mi
             JOIN messages m ON m.id = mi.message_id
             JOIN message_labels ml ON ml.message_id = m.id
             JOIN labels l ON l.id = ml.label_id
               AND l.account_id = m.account_id
               AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
             WHERE mi.account_id IN (SELECT value FROM json_each(?1))
               AND mi.breakthrough = 1
               AND mi.dismissed_at IS NULL
               AND m.date >= ?2
               AND (m.flags & ?3) = 0
               AND m.thread_id NOT IN (SELECT value FROM json_each(?4))
               AND NOT EXISTS (SELECT 1 FROM snoozed s WHERE s.message_id = m.id)
               AND NOT EXISTS (
                   SELECT 1 FROM screener_decisions sd
                   WHERE sd.account_id = m.account_id
                     AND sd.sender_email = lower(m.from_email)
                     AND sd.disposition = 'deny'
               )
               AND NOT EXISTS (
                   SELECT 1 FROM messages r
                   WHERE r.thread_id = m.thread_id
                     AND r.account_id = m.account_id
                     AND r.direction = 'outbound'
                     AND r.date > m.date
                     AND (r.flags & ?5) = 0
               )",
        )
        .bind(account_ids_json(accounts)?)
        .bind(since.timestamp())
        .bind(hidden_inbound_flags())
        .bind(thread_ids_json(&excluded)?)
        .bind(hidden_outbound_flags())
        .fetch_one(self.reader())
        .await?;
        Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
    }

    pub async fn count_unaccounted_inbox(
        &self,
        accounts: &[AccountId],
        visible_threads: &HashSet<ThreadId>,
    ) -> Result<UnaccountedInboxSummary, sqlx::Error> {
        if accounts.is_empty() {
            return Ok(UnaccountedInboxSummary::default());
        }
        let started_at = Instant::now();
        let accounts_param = account_ids_json(accounts)?;
        let visible_list: Vec<ThreadId> = visible_threads.iter().cloned().collect();
        let visible_param = thread_ids_json(&visible_list)?;
        let hidden = hidden_inbound_flags();
        let read = read_flag();

        let counts_row = sqlx::query(
            "WITH unread_threads AS (
                 SELECT DISTINCT m.thread_id
                 FROM labels l
                 CROSS JOIN message_labels ml ON ml.label_id = l.id
                 CROSS JOIN messages m ON m.id = ml.message_id
                 WHERE l.account_id IN (SELECT value FROM json_each(?1))
                   AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
                   AND m.account_id = l.account_id
                   AND m.direction != 'outbound'
                   AND (m.flags & ?2) = 0
                   AND (m.flags & ?3) = 0
                   AND NOT EXISTS (SELECT 1 FROM snoozed s WHERE s.message_id = m.id)
             )
             SELECT
                 COUNT(*) AS total_unread,
                 COALESCE(SUM(CASE WHEN thread_id NOT IN (SELECT value FROM json_each(?4)) THEN 1 ELSE 0 END), 0) AS unaccounted_unread
             FROM unread_threads",
        )
        .bind(&accounts_param)
        .bind(hidden)
        .bind(read)
        .bind(&visible_param)
        .fetch_one(self.reader())
        .await?;

        let inbox_unread_total =
            u32::try_from(counts_row.try_get::<i64, _>("total_unread")?.max(0)).unwrap_or(u32::MAX);
        let unread_count =
            u32::try_from(counts_row.try_get::<i64, _>("unaccounted_unread")?.max(0))
                .unwrap_or(u32::MAX);

        let mut sample_senders = Vec::new();
        let mut sample_subjects = Vec::new();
        if unread_count > 0 {
            let sample_rows = sqlx::query(
                "SELECT m.from_name, m.from_email, m.subject, MAX(m.date) AS latest_date
                 FROM labels l
                 CROSS JOIN message_labels ml ON ml.label_id = l.id
                 CROSS JOIN messages m ON m.id = ml.message_id
                 WHERE l.account_id IN (SELECT value FROM json_each(?1))
                   AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
                   AND m.account_id = l.account_id
                   AND m.direction != 'outbound'
                   AND (m.flags & ?2) = 0
                   AND (m.flags & ?3) = 0
                   AND m.thread_id NOT IN (SELECT value FROM json_each(?4))
                   AND NOT EXISTS (SELECT 1 FROM snoozed s WHERE s.message_id = m.id)
                 GROUP BY m.thread_id
                 ORDER BY latest_date DESC
                 LIMIT 12",
            )
            .bind(&accounts_param)
            .bind(hidden)
            .bind(read)
            .bind(&visible_param)
            .fetch_all(self.reader())
            .await?;

            let mut seen_senders = HashSet::new();
            for row in sample_rows {
                if sample_senders.len() < 3 {
                    let name: Option<String> = row.try_get("from_name")?;
                    let email: String = row.try_get("from_email")?;
                    let label = name
                        .map(|n| n.trim().to_string())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(email);
                    if seen_senders.insert(label.to_ascii_lowercase()) {
                        sample_senders.push(label);
                    }
                }
                if sample_subjects.len() < 3 {
                    let subject: String = row.try_get("subject")?;
                    let trimmed = subject.trim();
                    if !trimmed.is_empty() {
                        sample_subjects.push(trimmed.to_string());
                    }
                }
                if sample_senders.len() >= 3 && sample_subjects.len() >= 3 {
                    break;
                }
            }
        }
        trace_query(
            "importance.unaccounted_inbox",
            started_at,
            unread_count as usize,
        );
        Ok(UnaccountedInboxSummary {
            unread_count,
            inbox_unread_total,
            sample_senders,
            sample_subjects,
        })
    }
}
