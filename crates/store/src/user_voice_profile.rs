use crate::{decode_id, decode_json, decode_timestamp, encode_json};
use chrono::{DateTime, Utc};
use futures::TryStreamExt;
use mxr_core::id::{AccountId, MessageId};
use serde::{Deserialize, Serialize};
use sqlx::Row;

const MAX_VOICE_TEXT_PLAIN_CHARS: i64 = 32_768;
const MAX_VOICE_TEXT_HTML_CHARS: i64 = 65_536;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserVoiceRegisterMode {
    pub name: String,
    pub formality_score: f64,
    pub avg_sentence_len: f64,
    pub exemplar_message_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserVoiceProfileRecord {
    pub account_id: AccountId,
    pub formality_score: f64,
    pub avg_sentence_len: f64,
    pub msg_count_used: u32,
    pub metrics_json: String,
    pub register_modes: Vec<UserVoiceRegisterMode>,
    pub computed_at: DateTime<Utc>,
    pub source_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserVoiceMessageSample {
    pub message_id: MessageId,
    pub body: String,
    pub date: DateTime<Utc>,
}

impl super::Store {
    pub async fn upsert_user_voice_profile(
        &self,
        record: &UserVoiceProfileRecord,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"INSERT INTO user_voice_profile
               (account_id, formality_score, avg_sentence_len, msg_count_used, metrics_json,
                register_modes_json, computed_at, source_hash)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT(account_id) DO UPDATE SET
                 formality_score = excluded.formality_score,
                 avg_sentence_len = excluded.avg_sentence_len,
                 msg_count_used = excluded.msg_count_used,
                 metrics_json = excluded.metrics_json,
                 register_modes_json = excluded.register_modes_json,
                 computed_at = excluded.computed_at,
                 source_hash = excluded.source_hash"#,
        )
        .bind(record.account_id.as_str())
        .bind(record.formality_score)
        .bind(record.avg_sentence_len)
        .bind(record.msg_count_used as i64)
        .bind(&record.metrics_json)
        .bind(encode_json(&record.register_modes)?)
        .bind(record.computed_at.timestamp())
        .bind(&record.source_hash)
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn get_user_voice_profile(
        &self,
        account_id: &AccountId,
    ) -> Result<Option<UserVoiceProfileRecord>, sqlx::Error> {
        let row = sqlx::query(
            r#"SELECT account_id, formality_score, avg_sentence_len, msg_count_used,
                      metrics_json, register_modes_json, computed_at, source_hash
               FROM user_voice_profile WHERE account_id = ?"#,
        )
        .bind(account_id.as_str())
        .fetch_optional(self.reader())
        .await?;
        row.map(|row| {
            Ok(UserVoiceProfileRecord {
                account_id: decode_id(row.get::<String, _>("account_id").as_str())?,
                formality_score: row.get("formality_score"),
                avg_sentence_len: row.get("avg_sentence_len"),
                msg_count_used: row.get::<i64, _>("msg_count_used") as u32,
                metrics_json: row.get("metrics_json"),
                register_modes: decode_json(&row.get::<String, _>("register_modes_json"))?,
                computed_at: decode_timestamp(row.get("computed_at"))?,
                source_hash: row.get("source_hash"),
            })
        })
        .transpose()
    }

    pub async fn recent_user_voice_messages(
        &self,
        account_id: &AccountId,
        limit: u32,
    ) -> Result<Vec<UserVoiceMessageSample>, sqlx::Error> {
        self.map_recent_user_voice_messages(account_id, limit, 0, std::convert::identity)
            .await
    }

    pub async fn map_recent_user_voice_messages<T>(
        &self,
        account_id: &AccountId,
        limit: u32,
        minimum: u32,
        mut map: impl FnMut(UserVoiceMessageSample) -> T,
    ) -> Result<Vec<T>, sqlx::Error> {
        let mut rows = sqlx::query(
            r#"SELECT m.id, m.date,
                      COALESCE(
                        substr(b.text_plain, 1, ?1),
                        substr(b.text_html, 1, ?2),
                        m.snippet
                      ) AS body
               FROM messages m
               LEFT JOIN bodies b ON b.message_id = m.id
               WHERE m.account_id = ?3
                 AND m.direction = 'outbound'
                 AND m.list_id IS NULL
                 AND (?4 = 0 OR EXISTS (
                    SELECT 1 FROM messages
                    WHERE account_id = ?3 AND direction = 'outbound' AND list_id IS NULL
                    LIMIT 1 OFFSET ?5
                 ))
               ORDER BY m.date DESC
               LIMIT ?6"#,
        )
        .bind(MAX_VOICE_TEXT_PLAIN_CHARS)
        .bind(MAX_VOICE_TEXT_HTML_CHARS)
        .bind(account_id.as_str())
        .bind(i64::from(minimum))
        .bind(i64::from(minimum.saturating_sub(1)))
        .bind(limit as i64)
        .fetch(self.reader());
        let mut samples = Vec::new();
        while let Some(row) = rows.try_next().await? {
            samples.push(map(UserVoiceMessageSample {
                message_id: decode_id(row.get::<String, _>("id").as_str())?,
                body: row.get("body"),
                date: decode_timestamp(row.get("date"))?,
            }));
        }
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_VOICE_TEXT_HTML_CHARS, MAX_VOICE_TEXT_PLAIN_CHARS};
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use chrono::{Duration, Utc};
    use mxr_core::types::{MessageBody, MessageDirection, MessageMetadata};

    #[tokio::test]
    async fn recent_user_voice_messages_caps_body_sizes_and_falls_back_to_html_or_snippet() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let base = Utc::now();

        let mut plain_msg = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        plain_msg.provider_id = "voice-plain".into();
        plain_msg.date = base + Duration::minutes(1);

        let mut html_msg = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        html_msg.provider_id = "voice-html".into();
        html_msg.date = base + Duration::minutes(2);

        let mut snippet_msg = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        snippet_msg.provider_id = "voice-snippet".into();
        snippet_msg.snippet = "fallback snippet text".into();
        snippet_msg.date = base + Duration::minutes(3);

        for msg in [&plain_msg, &html_msg, &snippet_msg] {
            store
                .upsert_envelope_with_direction(msg, MessageDirection::Outbound)
                .await
                .unwrap();
        }
        store
            .insert_body(&MessageBody {
                message_id: plain_msg.id.clone(),
                text_plain: Some("p".repeat(MAX_VOICE_TEXT_PLAIN_CHARS as usize + 5_000)),
                text_html: Some("h".repeat(MAX_VOICE_TEXT_HTML_CHARS as usize + 5_000)),
                attachments: Vec::new(),
                fetched_at: base,
                metadata: MessageMetadata::default(),
            })
            .await
            .unwrap();
        store
            .insert_body(&MessageBody {
                message_id: html_msg.id.clone(),
                text_plain: None,
                text_html: Some("x".repeat(MAX_VOICE_TEXT_HTML_CHARS as usize + 5_000)),
                attachments: Vec::new(),
                fetched_at: base,
                metadata: MessageMetadata::default(),
            })
            .await
            .unwrap();

        let insufficient = store
            .map_recent_user_voice_messages(&account.id, 500, 20, |_| ())
            .await
            .unwrap();
        assert!(insufficient.is_empty());

        let newest = store
            .map_recent_user_voice_messages(&account.id, 1, 3, |sample| sample.message_id)
            .await
            .unwrap();
        assert_eq!(newest, vec![snippet_msg.id.clone()]);

        let samples = store
            .recent_user_voice_messages(&account.id, 10)
            .await
            .unwrap();
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0].message_id, snippet_msg.id);
        assert_eq!(samples[0].body, "fallback snippet text");
        assert_eq!(samples[1].message_id, html_msg.id);
        assert_eq!(samples[1].body.len(), MAX_VOICE_TEXT_HTML_CHARS as usize);
        assert!(samples[1].body.bytes().all(|byte| byte == b'x'));
        assert_eq!(samples[2].message_id, plain_msg.id);
        assert_eq!(samples[2].body.len(), MAX_VOICE_TEXT_PLAIN_CHARS as usize);
        assert!(samples[2].body.bytes().all(|byte| byte == b'p'));
    }
}
