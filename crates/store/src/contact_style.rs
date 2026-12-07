use crate::{decode_id, decode_timestamp, trace_lookup, trace_query};
use chrono::{DateTime, Utc};
use futures::TryStreamExt;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{Address, MessageDirection};
use sqlx::Row;
use std::collections::{BTreeSet, HashMap, HashSet};

const MAX_CONTACT_TEXT_PLAIN_CHARS: i64 = 32_768;
const MAX_CONTACT_TEXT_HTML_CHARS: i64 = 65_536;

#[derive(Debug, Clone, PartialEq)]
pub struct ContactStyleRecord {
    pub account_id: AccountId,
    pub email: String,
    pub formality_score: f64,
    pub formality_score_theirs: f64,
    pub avg_sentence_len: f64,
    pub avg_sentence_len_theirs: f64,
    pub msg_count_used: u32,
    pub msg_count_used_theirs: u32,
    pub metrics_json: String,
    pub metrics_json_theirs: String,
    pub computed_at: DateTime<Utc>,
    pub source_hash: String,
    pub drift_detected: bool,
    pub drift_reason: Option<String>,
    pub drift_detected_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationshipMessageSample {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub direction: MessageDirection,
    pub from_email: String,
    pub is_list_sender: bool,
    pub body: String,
    pub date: DateTime<Utc>,
}

impl super::Store {
    pub async fn upsert_contact_style(
        &self,
        record: &ContactStyleRecord,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"INSERT INTO contact_style
               (account_id, email, formality_score, formality_score_theirs,
                avg_sentence_len, avg_sentence_len_theirs, msg_count_used,
                msg_count_used_theirs, metrics_json, metrics_json_theirs,
                computed_at, source_hash, drift_detected, drift_reason, drift_detected_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT(account_id, email) DO UPDATE SET
                 formality_score = excluded.formality_score,
                 formality_score_theirs = excluded.formality_score_theirs,
                 avg_sentence_len = excluded.avg_sentence_len,
                 avg_sentence_len_theirs = excluded.avg_sentence_len_theirs,
                 msg_count_used = excluded.msg_count_used,
                 msg_count_used_theirs = excluded.msg_count_used_theirs,
                 metrics_json = excluded.metrics_json,
                 metrics_json_theirs = excluded.metrics_json_theirs,
                 computed_at = excluded.computed_at,
                 source_hash = excluded.source_hash,
                 drift_detected = excluded.drift_detected,
                 drift_reason = excluded.drift_reason,
                 drift_detected_at = excluded.drift_detected_at"#,
        )
        .bind(record.account_id.as_str())
        .bind(&record.email)
        .bind(record.formality_score)
        .bind(record.formality_score_theirs)
        .bind(record.avg_sentence_len)
        .bind(record.avg_sentence_len_theirs)
        .bind(record.msg_count_used as i64)
        .bind(record.msg_count_used_theirs as i64)
        .bind(&record.metrics_json)
        .bind(&record.metrics_json_theirs)
        .bind(record.computed_at.timestamp())
        .bind(&record.source_hash)
        .bind(record.drift_detected as i64)
        .bind(&record.drift_reason)
        .bind(record.drift_detected_at.map(|value| value.timestamp()))
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn get_contact_style(
        &self,
        account_id: &AccountId,
        email: &str,
    ) -> Result<Option<ContactStyleRecord>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let row = sqlx::query(
            r#"SELECT account_id, email, formality_score, formality_score_theirs,
                      avg_sentence_len, avg_sentence_len_theirs, msg_count_used,
                      msg_count_used_theirs, metrics_json, metrics_json_theirs,
                       computed_at, source_hash, drift_detected, drift_reason, drift_detected_at
               FROM contact_style
               WHERE account_id = ? AND email = ? COLLATE NOCASE"#,
        )
        .bind(account_id.as_str())
        .bind(email)
        .fetch_optional(self.reader())
        .await?;
        trace_lookup("contact_style.get", started_at, row.is_some());
        row.map(row_to_contact_style).transpose()
    }

    /// Counterparty addresses for a set of messages.
    ///
    /// Sync calls this with a whole provider page, so the rows come back in
    /// chunked `IN (...)` queries and each account's owned addresses are
    /// read once rather than once per message.
    pub async fn relationship_contacts_for_messages(
        &self,
        message_ids: &[MessageId],
    ) -> Result<Vec<(AccountId, String)>, sqlx::Error> {
        let mut conn = self.reader().acquire().await?;
        relationship_contacts_for_messages_tx(&mut conn, message_ids).await
    }
}

pub(crate) async fn relationship_contacts_for_messages_tx(
    conn: &mut sqlx::SqliteConnection,
    message_ids: &[MessageId],
) -> Result<Vec<(AccountId, String)>, sqlx::Error> {
    let mut contacts = BTreeSet::<(String, String)>::new();
    let mut owned_by_account: HashMap<String, HashSet<String>> = HashMap::new();

    for chunk in message_ids.chunks(crate::SQLITE_BIND_CHUNK) {
        let placeholders: Vec<String> = chunk.iter().map(|_| "?".to_string()).collect();
        let sql = format!(
            r#"SELECT account_id, from_email, to_addrs, cc_addrs, bcc_addrs, direction
               FROM messages WHERE id IN ({})"#,
            placeholders.join(", ")
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
        for message_id in chunk {
            query = query.bind(message_id.as_str());
        }

        for row in query.fetch_all(&mut *conn).await? {
            let account_id: AccountId = decode_id(row.get::<String, _>("account_id").as_str())?;
            let account_id_str = account_id.as_str();
            if !owned_by_account.contains_key(&account_id_str) {
                let configured: Option<String> =
                    sqlx::query_scalar("SELECT email FROM accounts WHERE id = ?")
                        .bind(&account_id_str)
                        .fetch_optional(&mut *conn)
                        .await?
                        .map(|email: String| email.to_ascii_lowercase());
                let addresses: Vec<String> =
                    sqlx::query_scalar("SELECT email FROM account_addresses WHERE account_id = ?")
                        .bind(&account_id_str)
                        .fetch_all(&mut *conn)
                        .await?;
                let owned = addresses
                    .into_iter()
                    .map(|email| email.to_ascii_lowercase())
                    .chain(configured)
                    .collect::<HashSet<_>>();
                owned_by_account.insert(account_id_str.clone(), owned);
            }
            let owned = &owned_by_account[&account_id_str];
            let direction =
                MessageDirection::from_db_str(row.get::<String, _>("direction").as_str())
                    .unwrap_or(MessageDirection::Unknown);
            if direction == MessageDirection::Outbound {
                for address in parse_addresses(&row.get::<String, _>("to_addrs"))?
                    .into_iter()
                    .chain(parse_addresses(&row.get::<String, _>("cc_addrs"))?)
                    .chain(parse_addresses(&row.get::<String, _>("bcc_addrs"))?)
                {
                    insert_contact(&mut contacts, &account_id_str, owned, &address.email);
                }
            } else {
                insert_contact(
                    &mut contacts,
                    &account_id_str,
                    owned,
                    &row.get::<String, _>("from_email"),
                );
            }
        }
    }

    contacts
        .into_iter()
        .map(|(account_id, email)| Ok((decode_id(&account_id)?, email)))
        .collect()
}

impl super::Store {
    pub async fn recent_contact_messages(
        &self,
        account_id: &AccountId,
        email: &str,
        limit: u32,
    ) -> Result<Vec<RelationshipMessageSample>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let sql = format!(
            r#"SELECT m.id, m.account_id, m.thread_id, m.direction, m.from_email,
                      CASE WHEN m.list_id IS NOT NULL THEN 1 ELSE 0 END AS is_list_sender,
                      COALESCE(
                        substr(b.text_plain, 1, ?),
                        substr(b.text_html, 1, ?),
                        m.snippet
                      ) AS body,
                      m.date
               FROM messages m
               LEFT JOIN bodies b ON b.message_id = m.id
               WHERE m.account_id = ?
                 AND (
                   LOWER(m.from_email) = LOWER(?)
                   OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                   OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                   OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                 )
                 AND {live}
               ORDER BY m.date DESC
               LIMIT ?"#,
            live = crate::places::live_mail_sql("m")
        );
        let mut rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(MAX_CONTACT_TEXT_PLAIN_CHARS)
            .bind(MAX_CONTACT_TEXT_HTML_CHARS)
            .bind(account_id.as_str())
            .bind(email)
            .bind(email)
            .bind(email)
            .bind(email)
            .bind(limit as i64)
            .fetch(self.reader());
        let mut samples = Vec::new();
        while let Some(row) = rows.try_next().await? {
            samples.push(row_to_message_sample(row)?);
        }
        trace_query("contact_style.recent_messages", started_at, samples.len());
        Ok(samples)
    }

    pub async fn count_recent_contact_messages_since(
        &self,
        account_id: &AccountId,
        email: &str,
        since: DateTime<Utc>,
        recent_limit: u32,
    ) -> Result<usize, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let sql = format!(
            r#"SELECT COUNT(*) FROM (
                 SELECT m.date, m.list_id
                 FROM messages m
                 WHERE m.account_id = ?
                   AND (
                     LOWER(m.from_email) = LOWER(?)
                     OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                     OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                     OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                   )
                   AND {live}
                 ORDER BY m.date DESC
                 LIMIT ?
               ) recent
               WHERE recent.list_id IS NULL AND recent.date > ?"#,
            live = crate::places::live_mail_sql("m")
        );
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(account_id.as_str())
            .bind(email)
            .bind(email)
            .bind(email)
            .bind(email)
            .bind(recent_limit as i64)
            .bind(since.timestamp())
            .fetch_one(self.reader())
            .await?;
        let count = usize::try_from(count).unwrap_or(0);
        trace_query("contact_style.count_recent_since", started_at, count);
        Ok(count)
    }

    pub async fn latest_contact_message_date(
        &self,
        account_id: &AccountId,
        email: &str,
    ) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
        let sql = format!(
            r#"SELECT m.date
               FROM messages m
               WHERE m.account_id = ?
                 AND (
                   LOWER(m.from_email) = LOWER(?)
                   OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                   OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                   OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE LOWER(json_extract(value, '$.email')) = LOWER(?))
                 )
                 AND {live}
               ORDER BY m.date DESC
               LIMIT 1"#,
            live = crate::places::live_mail_sql("m")
        );
        let date: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(account_id.as_str())
            .bind(email)
            .bind(email)
            .bind(email)
            .bind(email)
            .fetch_optional(self.reader())
            .await?;
        date.map(decode_timestamp).transpose()
    }
}

fn row_to_contact_style(row: sqlx::sqlite::SqliteRow) -> Result<ContactStyleRecord, sqlx::Error> {
    Ok(ContactStyleRecord {
        account_id: decode_id(row.get::<String, _>("account_id").as_str())?,
        email: row.get("email"),
        formality_score: row.get("formality_score"),
        formality_score_theirs: row.get("formality_score_theirs"),
        avg_sentence_len: row.get("avg_sentence_len"),
        avg_sentence_len_theirs: row.get("avg_sentence_len_theirs"),
        msg_count_used: row.get::<i64, _>("msg_count_used") as u32,
        msg_count_used_theirs: row.get::<i64, _>("msg_count_used_theirs") as u32,
        metrics_json: row.get("metrics_json"),
        metrics_json_theirs: row.get("metrics_json_theirs"),
        computed_at: decode_timestamp(row.get("computed_at"))?,
        source_hash: row.get("source_hash"),
        drift_detected: row.get::<i64, _>("drift_detected") != 0,
        drift_reason: row.get("drift_reason"),
        drift_detected_at: crate::decode_optional_timestamp(row.get("drift_detected_at"))?,
    })
}

fn row_to_message_sample(
    row: sqlx::sqlite::SqliteRow,
) -> Result<RelationshipMessageSample, sqlx::Error> {
    Ok(RelationshipMessageSample {
        message_id: decode_id(row.get::<String, _>("id").as_str())?,
        account_id: decode_id(row.get::<String, _>("account_id").as_str())?,
        thread_id: decode_id(row.get::<String, _>("thread_id").as_str())?,
        direction: MessageDirection::from_db_str(row.get::<String, _>("direction").as_str())
            .unwrap_or(MessageDirection::Unknown),
        from_email: row.get("from_email"),
        is_list_sender: row.get::<i64, _>("is_list_sender") != 0,
        body: row.get("body"),
        date: decode_timestamp(row.get("date"))?,
    })
}

fn parse_addresses(value: &str) -> Result<Vec<Address>, sqlx::Error> {
    serde_json::from_str(value).map_err(sqlx::Error::decode)
}

fn insert_contact(
    contacts: &mut BTreeSet<(String, String)>,
    account_id: &str,
    owned: &HashSet<String>,
    email: &str,
) {
    let email = email.trim().to_ascii_lowercase();
    if email.is_empty() || owned.contains(&email) {
        return;
    }
    contacts.insert((account_id.to_string(), email));
}

#[cfg(test)]
mod tests {
    use super::{MAX_CONTACT_TEXT_HTML_CHARS, MAX_CONTACT_TEXT_PLAIN_CHARS};
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use chrono::{Duration, Utc};
    use mxr_core::types::{MessageBody, MessageDirection, MessageMetadata};

    #[tokio::test]
    async fn recent_contact_messages_caps_body_sizes_and_counts_without_bodies() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let base = Utc::now();

        let mut big_plain = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        big_plain.provider_id = "big-plain".into();
        big_plain.date = base + Duration::minutes(1);
        let mut big_html = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        big_html.provider_id = "big-html".into();
        big_html.date = base + Duration::minutes(2);
        let mut list_msg = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        list_msg.provider_id = "list-msg".into();
        list_msg.date = base + Duration::minutes(3);

        for msg in [&big_plain, &big_html, &list_msg] {
            store
                .upsert_envelope_with_direction(msg, MessageDirection::Inbound)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE messages SET list_id = 'news.example.com' WHERE id = ?")
            .bind(list_msg.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();
        store
            .insert_body(&MessageBody {
                message_id: big_plain.id.clone(),
                text_plain: Some("p".repeat(MAX_CONTACT_TEXT_PLAIN_CHARS as usize + 5_000)),
                text_html: Some("h".repeat(MAX_CONTACT_TEXT_HTML_CHARS as usize + 5_000)),
                attachments: Vec::new(),
                fetched_at: base,
                metadata: MessageMetadata::default(),
            })
            .await
            .unwrap();
        store
            .insert_body(&MessageBody {
                message_id: big_html.id.clone(),
                text_plain: None,
                text_html: Some("x".repeat(MAX_CONTACT_TEXT_HTML_CHARS as usize + 5_000)),
                attachments: Vec::new(),
                fetched_at: base,
                metadata: MessageMetadata::default(),
            })
            .await
            .unwrap();

        let samples = store
            .recent_contact_messages(&account.id, "alice@example.com", 10)
            .await
            .unwrap();
        assert_eq!(samples.len(), 3);
        let plain_sample = samples
            .iter()
            .find(|sample| sample.message_id == big_plain.id)
            .expect("plain sample");
        assert_eq!(
            plain_sample.body.len(),
            MAX_CONTACT_TEXT_PLAIN_CHARS as usize
        );
        assert!(plain_sample.body.bytes().all(|byte| byte == b'p'));
        let html_sample = samples
            .iter()
            .find(|sample| sample.message_id == big_html.id)
            .expect("html sample");
        assert_eq!(html_sample.body.len(), MAX_CONTACT_TEXT_HTML_CHARS as usize);
        assert!(html_sample.body.bytes().all(|byte| byte == b'x'));

        let count = store
            .count_recent_contact_messages_since(&account.id, "alice@example.com", base, 10)
            .await
            .unwrap();
        assert_eq!(count, 2);
        let latest = store
            .latest_contact_message_date(&account.id, "alice@example.com")
            .await
            .unwrap();
        assert_eq!(
            latest.map(|dt| dt.timestamp()),
            Some(list_msg.date.timestamp())
        );
        assert_eq!(
            store
                .latest_contact_message_date(&account.id, "missing@example.com")
                .await
                .unwrap(),
            None
        );
    }
}
