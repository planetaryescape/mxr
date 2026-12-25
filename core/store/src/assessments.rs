//! Stored classifier answers. Reads never materialize or repair them.
use crate::{decode_json, encode_json};
use mxr_core::{assessment::MailAssessment, AccountId, MessageId, ThreadId};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;

const DIRTY_THREAD_SIZES: &str = "SELECT i.thread_id, COALESCE((
    SELECT SUM(COALESCE(octet_length(b.text_plain), 0) + COALESCE(octet_length(b.text_html), 0))
    FROM messages m JOIN bodies b ON b.message_id = m.id
    WHERE m.account_id = i.account_id AND m.thread_id = i.thread_id
 ), 0)";
const PAGE_BODY_BYTES: i64 = 1024 * 1024;
const DIRTY_THREAD_PAGE: &str = "(i.dirty = 1 OR i.effective_revision > i.revision)
    AND i.thread_id > COALESCE(?2, '') ORDER BY i.thread_id LIMIT 100";
const CHECKED_SENDERS: &str = "WITH checked AS MATERIALIZED (
    SELECT json_extract(value, '$[0]') AS email, json_extract(value, '$[1]') AS revision,
        json_extract(value, '$[2]') AS facts
    FROM json_each(?2)
 )";
const UNSETTLED_SENDERS: &str = "SELECT email, revision
    FROM assessment_sender_inputs INDEXED BY idx_assessment_sender_unsettled
    WHERE account_id = ?1
        AND (facts IS NULL OR facts_revision IS NULL OR revision > facts_revision)
    ORDER BY (facts_revision IS NOT NULL AND revision <= facts_revision), email
    LIMIT ?2";
const UNSETTLED_THREAD_SENDERS: &str =
    "SELECT DISTINCT s.email, s.revision FROM json_each(?2) wanted
    CROSS JOIN messages m ON m.account_id = ?1 AND m.thread_id = wanted.value
    CROSS JOIN assessment_sender_inputs s
        ON s.account_id = m.account_id AND s.email = lower(m.from_email)
    WHERE m.direction != 'outbound'
        AND (s.facts_revision IS NULL OR s.revision > s.facts_revision)";
const SENDER_SPELLINGS: &str =
    "SELECT DISTINCT wanted.value, m.from_email FROM json_each(?2) wanted
    CROSS JOIN messages m INDEXED BY idx_assessment_sender
        ON m.account_id = ?1 AND lower(m.from_email) = wanted.value
    WHERE m.direction != 'outbound'";
const ACKNOWLEDGE_BATCH: &str = "WITH expected AS MATERIALIZED (SELECT key, value FROM json_each(?2)) UPDATE assessment_thread_inputs SET dirty = 0, revision = expected.value FROM expected WHERE account_id = ?1 AND thread_id = expected.key AND (dirty != 0 OR revision != expected.value)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsettledSender {
    pub email: String,
    pub revision: i64,
}

fn unsettled_senders(rows: Vec<(String, i64)>) -> Vec<UnsettledSender> {
    rows.into_iter()
        .map(|(email, revision)| UnsettledSender { email, revision })
        .collect()
}

/// Where a page of [`Store::dirty_inbox_assessment_threads`] ended.
///
/// [`Store::dirty_inbox_assessment_threads`]: super::Store::dirty_inbox_assessment_threads
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxPageEnd {
    newest: i64,
    thread: ThreadId,
}

fn page_length(body_bytes: impl Iterator<Item = i64>) -> usize {
    let mut remaining = PAGE_BODY_BYTES;
    let mut page = 0;
    for bytes in body_bytes {
        if remaining <= 0 || (page > 0 && bytes > remaining) {
            break;
        }
        remaining -= bytes;
        page += 1;
    }
    page
}

impl super::Store {
    pub async fn unsettled_assessment_senders(
        &self,
        account: &AccountId,
        limit: u32,
    ) -> Result<Vec<UnsettledSender>, sqlx::Error> {
        sqlx::query_as(UNSETTLED_SENDERS)
            .bind(account.as_str())
            .bind(limit)
            .fetch_all(self.reader())
            .await
            .map(unsettled_senders)
    }

    pub async fn unsettled_thread_senders(
        &self,
        account: &AccountId,
        threads: &[ThreadId],
    ) -> Result<Vec<UnsettledSender>, sqlx::Error> {
        sqlx::query_as(UNSETTLED_THREAD_SENDERS)
            .bind(account.as_str())
            .bind(encode_json(&threads)?)
            .fetch_all(self.reader())
            .await
            .map(unsettled_senders)
    }

    pub async fn sender_spellings(
        &self,
        account: &AccountId,
        emails: &[String],
    ) -> Result<HashMap<String, Vec<String>>, sqlx::Error> {
        if emails.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(String, String)> = sqlx::query_as(SENDER_SPELLINGS)
            .bind(account.as_str())
            .bind(encode_json(&emails)?)
            .fetch_all(self.reader())
            .await?;
        let mut spellings: HashMap<String, Vec<String>> = HashMap::new();
        for (email, spelling) in rows {
            spellings.entry(email).or_default().push(spelling);
        }
        Ok(spellings)
    }

    pub async fn settle_assessment_senders(
        &self,
        account: &AccountId,
        checked: &[(String, i64, String)],
    ) -> Result<u64, sqlx::Error> {
        if checked.is_empty() {
            return Ok(0);
        }
        let checked = encode_json(&checked)?;
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let restored = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{CHECKED_SENDERS} UPDATE assessment_sender_inputs
             SET revision = assessment_sender_inputs.facts_revision
             FROM checked
             WHERE assessment_sender_inputs.account_id = ?1
                 AND assessment_sender_inputs.email = checked.email
                 AND assessment_sender_inputs.revision = checked.revision
                 AND assessment_sender_inputs.facts = checked.facts
                 AND assessment_sender_inputs.facts_revision < assessment_sender_inputs.revision"
        )))
        .bind(account.as_str())
        .bind(&checked)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let recorded = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{CHECKED_SENDERS} UPDATE assessment_sender_inputs
             SET facts_revision = assessment_sender_inputs.revision, facts = checked.facts
             FROM checked
             WHERE assessment_sender_inputs.account_id = ?1
                 AND assessment_sender_inputs.email = checked.email
                 AND assessment_sender_inputs.revision = checked.revision
                 AND (assessment_sender_inputs.facts IS NOT checked.facts
                     OR assessment_sender_inputs.facts_revision IS NULL)"
        )))
        .bind(account.as_str())
        .bind(&checked)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        if restored > 0 {
            self.change_feed().record();
        }
        Ok(restored + recorded)
    }

    pub async fn assessment_thread_revisions(
        &self,
        account: &AccountId,
        threads: &[ThreadId],
    ) -> Result<HashMap<ThreadId, i64>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as("SELECT w.value, COALESCE(i.effective_revision, -1) FROM json_each(?2) w LEFT JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = w.value")
            .bind(account.as_str()).bind(encode_json(&threads)?).fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(id, revision)| Ok((crate::decode_id(&id)?, revision)))
            .collect()
    }

    /// Commit one coherent batch or none of it. A rejected CAS is pending,
    /// whereas a SQL failure remains an error. Never return computed rows.
    pub async fn save_assessment_batch(
        &self,
        account: &AccountId,
        revisions: &HashMap<ThreadId, i64>,
        answers: &[MailAssessment],
    ) -> Result<bool, sqlx::Error> {
        self.save_assessment_facets(account, revisions, answers, &[])
            .await
    }

    /// Home and asks share one CAS and one commit, including dirty acknowledgement.
    pub async fn save_assessment_facets(
        &self,
        account: &AccountId,
        revisions: &HashMap<ThreadId, i64>,
        answers: &[MailAssessment],
        asks: &[mxr_core::asks::AskAssessment],
    ) -> Result<bool, sqlx::Error> {
        let expected = encode_json(revisions)?;
        if answers.is_empty() && asks.is_empty() {
            let (changed, dirty): (bool, bool) = sqlx::query_as("SELECT COALESCE(max(COALESCE(i.effective_revision, -1) != expected.value), 0), COALESCE(max(i.dirty != 0 OR i.revision != i.effective_revision), 0) FROM json_each(?2) expected LEFT JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = expected.key")
                .bind(account.as_str()).bind(&expected).fetch_one(self.reader()).await?;
            if changed || !dirty {
                return Ok(!changed);
            }
        }
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let changed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM json_each(?2) expected LEFT JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = expected.key WHERE COALESCE(i.effective_revision, -1) != expected.value)")
            .bind(account.as_str()).bind(&expected).fetch_one(&mut *tx).await?;
        if changed {
            tx.rollback().await?;
            return Ok(false);
        }
        for answer in answers {
            if answer.account_id != *account
                || answer.policy_version != mxr_core::assessment::CLASSIFIER_POLICY_VERSION
            {
                return Err(sqlx::Error::Protocol(
                    "home batch account or policy mismatch".into(),
                ));
            }
            let revision: Option<i64> = sqlx::query_scalar("SELECT expected.value FROM messages m JOIN json_each(?3) expected ON expected.key = m.thread_id WHERE m.id = ?1 AND m.account_id = ?2")
                .bind(answer.message_id.as_str()).bind(account.as_str()).bind(&expected).fetch_optional(&mut *tx).await?;
            let revision = revision.ok_or_else(|| {
                sqlx::Error::Protocol("home message outside observed threads".into())
            })?;
            sqlx::query("INSERT INTO mail_assessments (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(message_id, policy_version) DO UPDATE SET input_fingerprint = excluded.input_fingerprint, input_revision = excluded.input_revision, assessment_json = excluded.assessment_json
                WHERE mail_assessments.input_fingerprint != excluded.input_fingerprint OR mail_assessments.input_revision != excluded.input_revision")
                .bind(answer.message_id.as_str()).bind(account.as_str()).bind(&answer.policy_version)
                .bind(&answer.input_fingerprint).bind(revision)
                .bind(encode_json(answer)?).execute(&mut *tx).await?;
        }
        crate::asks::write_asks(&mut tx, account, &expected, asks).await?;
        sqlx::query(ACKNOWLEDGE_BATCH)
            .bind(account.as_str())
            .bind(&expected)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn assessment_changes_since(
        &self,
        account: &AccountId,
        settled_revision: i64,
    ) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM assessment_thread_inputs WHERE account_id = ?1 AND dirty = 1)
                 OR EXISTS(SELECT 1 FROM assessment_sender_inputs WHERE account_id = ?1 AND revision > ?2)",
        )
        .bind(account.as_str())
        .bind(settled_revision)
        .fetch_one(self.reader())
        .await
    }

    pub async fn dirty_assessment_threads(
        &self,
        account: &AccountId,
        after: Option<&str>,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        self.dirty_assessment_page(
            format!("{DIRTY_THREAD_SIZES} FROM assessment_effective_thread_inputs i WHERE i.account_id = ?1 AND {DIRTY_THREAD_PAGE}"),
            account,
            after,
            None,
        )
        .await
    }

    /// The next unsorted Inbox conversations, newest first.
    pub async fn dirty_inbox_assessment_threads(
        &self,
        account: &AccountId,
        after: Option<&InboxPageEnd>,
    ) -> Result<(Vec<ThreadId>, Option<InboxPageEnd>), sqlx::Error> {
        let rows = sqlx::query_as::<_, (String, i64, i64)>(sqlx::AssertSqlSafe(format!(
            "WITH inbox_threads AS MATERIALIZED (
                SELECT m.thread_id, MAX(m.date) AS newest
                FROM labels l
                CROSS JOIN message_labels ml ON ml.label_id = l.id
                CROSS JOIN messages m ON m.id = ml.message_id
                WHERE l.account_id = ?1 AND l.provider_id = 'INBOX' AND m.account_id = ?1
                GROUP BY m.thread_id
             ), page AS MATERIALIZED (
                SELECT i.account_id, i.thread_id, t.newest FROM inbox_threads t
                CROSS JOIN assessment_effective_thread_inputs i
                    ON i.account_id = ?1 AND i.thread_id = t.thread_id
                WHERE (i.dirty = 1 OR i.effective_revision > i.revision)
                    AND (?2 IS NULL OR (-t.newest, t.thread_id) > (-?2, ?3))
                ORDER BY t.newest DESC, t.thread_id LIMIT 100
             )
             {DIRTY_THREAD_SIZES}, i.newest FROM page i ORDER BY i.newest DESC, i.thread_id"
        )))
        .bind(account.as_str())
        .bind(after.map(|end| end.newest))
        .bind(after.map(|end| end.thread.as_str()))
        .fetch_all(self.reader())
        .await?;
        let page = page_length(rows.iter().map(|(_, bytes, _)| *bytes));
        let threads = rows[..page]
            .iter()
            .map(|(id, _, _)| crate::decode_id(id))
            .collect::<Result<Vec<ThreadId>, _>>()?;
        let end = threads
            .last()
            .zip(rows[..page].last())
            .map(|(thread, (_, _, newest))| InboxPageEnd {
                newest: *newest,
                thread: thread.clone(),
            });
        Ok((threads, end))
    }

    pub async fn dirty_assessment_threads_since(
        &self,
        account: &AccountId,
        after: Option<&str>,
        settled_revision: i64,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        self.dirty_assessment_page(
            format!(
                "WITH changed AS MATERIALIZED (
                    SELECT thread_id FROM assessment_thread_inputs
                    WHERE account_id = ?1 AND dirty = 1 AND thread_id > COALESCE(?2, '')
                    UNION
                    SELECT m.thread_id FROM assessment_sender_inputs s
                    CROSS JOIN messages m ON m.account_id = s.account_id AND lower(m.from_email) = +s.email
                    WHERE s.account_id = ?1 AND s.revision > ?3 AND m.direction != 'outbound'
                      AND m.thread_id > COALESCE(?2, '')
                 )
                 {DIRTY_THREAD_SIZES} FROM changed c
                 CROSS JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = c.thread_id
                 WHERE {DIRTY_THREAD_PAGE}"
            ),
            account,
            after,
            Some(settled_revision),
        )
        .await
    }

    async fn dirty_assessment_page(
        &self,
        sql: String,
        account: &AccountId,
        after: Option<&str>,
        settled_revision: Option<i64>,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        let mut query = sqlx::query_as::<_, (String, i64)>(sqlx::AssertSqlSafe(sql))
            .bind(account.as_str())
            .bind(after);
        if let Some(revision) = settled_revision {
            query = query.bind(revision);
        }
        let rows = query.fetch_all(self.reader()).await?;
        let page = page_length(rows.iter().map(|(_, bytes)| *bytes));
        rows[..page]
            .iter()
            .map(|(id, _)| crate::decode_id(id))
            .collect()
    }

    /// Startup and config changes must also cover historical/no-arrivals mail.
    pub async fn invalidate_all_assessments(&self) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO assessment_thread_inputs (account_id, thread_id, revision, dirty) SELECT DISTINCT account_id, thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1 FROM messages WHERE 1 ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1")
            .execute(&mut *tx).await?;
        tx.commit().await
    }
    pub async fn assessment_report_rows(
        &self,
        accounts: &[AccountId],
        policy: &str,
        limit: u32,
    ) -> Result<Vec<Option<MailAssessment>>, sqlx::Error> {
        let rows = sqlx::query("SELECT a.assessment_json FROM messages m LEFT JOIN mail_assessments a ON a.message_id = m.id AND +a.account_id = m.account_id AND a.policy_version = ?2
            WHERE +m.account_id IN (SELECT value FROM json_each(?1)) AND m.direction != 'outbound' ORDER BY m.date DESC, m.id DESC LIMIT ?3")
            .bind(encode_json(&accounts.iter().map(AccountId::as_str).collect::<Vec<_>>())?).bind(policy).bind(limit.min(10001))
            .fetch_all(self.reader()).await?;
        rows.iter()
            .map(|row| {
                row.try_get::<Option<String>, _>("assessment_json")?
                    .map(|json| decode_json(&json))
                    .transpose()
            })
            .collect()
    }

    pub async fn assessment_input_revision(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT revision FROM assessment_inputs WHERE id = 1")
            .fetch_one(self.reader())
            .await
    }

    pub async fn assessments(
        &self,
        account: &AccountId,
        policy: &str,
    ) -> Result<HashMap<MessageId, MailAssessment>, sqlx::Error> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT assessment_json FROM mail_assessments WHERE account_id = ? AND policy_version = ? ORDER BY message_id")
            .bind(account.as_str()).bind(policy).fetch_all(self.reader()).await?;
        rows.iter()
            .map(|json| {
                let value: MailAssessment = decode_json(json)?;
                Ok((value.message_id.clone(), value))
            })
            .collect()
    }

    pub async fn assessments_for_messages(
        &self,
        account: &AccountId,
        policy: &str,
        ids: &[MessageId],
    ) -> Result<HashMap<MessageId, MailAssessment>, sqlx::Error> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT a.assessment_json FROM (SELECT DISTINCT value FROM json_each(?3)) wanted CROSS JOIN mail_assessments a ON a.message_id = wanted.value AND a.policy_version = ?2 AND +a.account_id = ?1 ORDER BY a.message_id")
            .bind(account.as_str()).bind(policy).bind(encode_json(&ids.iter().map(MessageId::as_str).collect::<Vec<_>>())?).fetch_all(self.reader()).await?;
        rows.iter()
            .map(|json| {
                let value: MailAssessment = decode_json(json)?;
                Ok((value.message_id.clone(), value))
            })
            .collect()
    }

    /// Reject a result if any observed input changed while it was being read.
    /// SQLite serializes this predicate with the input mutation's trigger.
    pub async fn save_assessment(
        &self,
        assessment: &MailAssessment,
        revision: i64,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query("INSERT INTO mail_assessments (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
            SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE (SELECT revision FROM assessment_inputs WHERE id = 1) = ?5
            AND EXISTS (SELECT 1 FROM messages WHERE id = ?1 AND account_id = ?2)
            ON CONFLICT(message_id, policy_version) DO UPDATE SET
                input_fingerprint = excluded.input_fingerprint, input_revision = excluded.input_revision, assessment_json = excluded.assessment_json
            WHERE mail_assessments.input_fingerprint != excluded.input_fingerprint")
            .bind(assessment.message_id.as_str()).bind(assessment.account_id.as_str()).bind(&assessment.policy_version)
            .bind(&assessment.input_fingerprint).bind(revision).bind(encode_json(assessment)?)
            .execute(self.writer()).await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn assessment_threads_page(
        &self,
        account: &AccountId,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT DISTINCT thread_id FROM messages WHERE account_id = ? AND (?2 IS NULL OR thread_id > ?2) ORDER BY thread_id LIMIT ?3")
            .bind(account.as_str()).bind(after).bind(limit.min(100)).fetch_all(self.reader()).await?;
        ids.iter().map(|id| crate::decode_id(id)).collect()
    }

    pub async fn assessment_versions(
        &self,
        accounts: &[AccountId],
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT DISTINCT policy_version FROM mail_assessments WHERE account_id IN (SELECT value FROM json_each(?)) AND policy_version NOT LIKE 'asks-%' ORDER BY policy_version")
            .bind(encode_json(&accounts.iter().map(AccountId::as_str).collect::<Vec<_>>())?).fetch_all(self.reader()).await
    }
}

pub fn assessment_fingerprint(input: &str) -> String {
    base16ct::lower::encode_string(&Sha256::digest(input.as_bytes()))
}

#[cfg(test)]
mod tests;
