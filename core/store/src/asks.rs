//! Asks use the assessment storage envelope with their own policy and shape.
//! Home rows stay inbound-only. No migration or replacement of old rows is needed.
use crate::facet_cache::MessageFacets;
use crate::{decode_json, encode_json, trace_query};
use futures::TryStreamExt;
use mxr_core::asks::{AskAssessment, ASKS_POLICY_VERSION};
use mxr_core::{AccountId, Address, MessageId, ThreadId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const FACETS_LAND_WAIT: Duration = Duration::from_millis(20);

const ASKS_FOR_MESSAGES: &str = "SELECT a.assessment_json FROM (SELECT DISTINCT value FROM json_each(?3)) requested CROSS JOIN mail_assessments a ON a.message_id = requested.value AND a.policy_version = ?2 AND +a.account_id = ?1 JOIN messages m ON m.id = a.message_id AND +m.account_id = a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id
            WHERE a.input_revision = i.effective_revision ORDER BY a.message_id";

const ASK_FRESHNESS_FOR_MESSAGES: &str = "SELECT a.message_id, a.input_fingerprint, json_extract(a.assessment_json, '$.pending_body'), COALESCE(json_extract(a.assessment_json, '$.context_token'), '') FROM (SELECT DISTINCT value FROM json_each(?3)) requested CROSS JOIN mail_assessments a ON a.message_id = requested.value AND a.policy_version = ?2 AND +a.account_id = ?1 JOIN messages m ON m.id = a.message_id AND +m.account_id = a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id
            WHERE a.input_revision = i.effective_revision";

/// The fields that decide whether an automatic asks to-do still stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskFreshness {
    pub input_fingerprint: String,
    pub pending_body: bool,
}

#[derive(Debug, Clone)]
pub struct UncertainAsk {
    pub thread_id: ThreadId,
    pub subject: String,
    pub from: Address,
    pub date: chrono::DateTime<chrono::Utc>,
    pub asks: AskAssessment,
}

const FACETS_FOR_MESSAGES: &str = "WITH requested AS (
            SELECT DISTINCT value AS id, ?1 AS account_id FROM json_each(?4)
        ), wanted AS MATERIALIZED (
            SELECT m.id AS message_id, m.account_id, m.thread_id
            FROM requested CROSS JOIN messages m USING (id, account_id)
        ), revisions AS MATERIALIZED (
            SELECT i.thread_id, i.effective_revision FROM (SELECT DISTINCT thread_id FROM wanted) threads
            CROSS JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = threads.thread_id
        )
        SELECT a.policy_version, a.assessment_json
        FROM wanted CROSS JOIN mail_assessments a USING (message_id, account_id)
        JOIN revisions i ON i.thread_id = wanted.thread_id AND i.effective_revision = a.input_revision
        WHERE a.policy_version = ?2
        UNION ALL SELECT s.policy_version, s.summary_json
        FROM wanted CROSS JOIN ask_view_summaries s USING (message_id, account_id)
        JOIN revisions i ON i.thread_id = wanted.thread_id AND i.effective_revision = s.input_revision
        WHERE s.policy_version = ?3";

const PRIOR_FACETS_FOR_MESSAGES: &str = "WITH requested AS (
            SELECT DISTINCT value AS message_id, ?1 AS account_id FROM json_each(?4)
        )
        SELECT a.policy_version, a.input_revision, a.assessment_json
        FROM requested CROSS JOIN mail_assessments a USING (message_id, account_id)
        WHERE a.policy_version = ?2
        UNION ALL SELECT s.policy_version, s.input_revision, s.summary_json
        FROM requested CROSS JOIN ask_view_summaries s USING (message_id, account_id)
        WHERE s.policy_version = ?3";

const UNCERTAIN_ASKS: &str = "SELECT m.thread_id, substr(m.subject, 1, 240), m.from_name, m.from_email, m.date, a.assessment_json
        FROM messages m
        CROSS JOIN ask_view_summaries s ON s.message_id = m.id AND s.account_id = m.account_id AND s.policy_version = ?2
        CROSS JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id
        CROSS JOIN mail_assessments a ON a.message_id = s.message_id AND a.policy_version = s.policy_version
        WHERE (?1 IS NULL OR m.account_id = ?1) AND (m.flags & ?4) = 0
            AND s.input_revision = i.effective_revision
            AND json_extract(s.summary_json, '$.context_token') = ?3
            AND EXISTS (SELECT 1 FROM json_each(s.summary_json, '$.answers') u WHERE u.value = 'not_sure')
            AND json_extract(s.summary_json, '$.owner_authored') = 0
            AND a.input_revision = s.input_revision
            AND json_extract(a.assessment_json, '$.pending_body') = 0
            AND NOT EXISTS (SELECT 1 FROM todos t WHERE t.source_message_id = m.id AND t.account_id = m.account_id AND t.state IN ('open', 'done', 'dismissed'))
        ORDER BY m.date DESC, m.id LIMIT 100";

const ASKS_LLM_CANDIDATES: &str = "WITH inbox_threads AS MATERIALIZED (
                 SELECT trp.thread_id
                 FROM thread_role_pages trp
                 WHERE trp.role = 'inbox'
                   AND trp.account_id = ?1
                   AND trp.latest_date >= ?3
             ),
             shortlist AS MATERIALIZED (
                 SELECT m.id,
                        m.thread_id,
                        s.input_revision,
                        m.date,
                        m.from_name,
                        m.from_email,
                        m.to_addrs,
                        m.cc_addrs,
                        m.subject,
                        json_extract(s.summary_json, '$.owner_authored') AS owner_authored,
                        json_extract(s.summary_json, '$.llm_verdict') AS llm_verdict,
                        CASE
                            WHEN COALESCE(c.total_outbound, 0) > 0 THEN COALESCE(c.total_outbound, 0)
                            WHEN EXISTS (
                                SELECT 1 FROM messages out_m
                                WHERE out_m.account_id = m.account_id
                                  AND out_m.thread_id = m.thread_id
                                  AND out_m.direction = 'outbound'
                            ) THEN 1
                            ELSE 0
                        END AS owner_sent_to,
                        COALESCE(c.total_inbound, 0) AS sender_inbound
                 FROM inbox_threads it
                 CROSS JOIN messages m
                   ON m.account_id = ?1
                  AND m.thread_id = it.thread_id
                  AND m.date >= ?3
                 CROSS JOIN ask_view_summaries s
                   ON s.message_id = m.id
                  AND +s.account_id = m.account_id
                  AND s.policy_version = ?2
                 LEFT JOIN contacts c
                   ON c.account_id = m.account_id
                  AND c.email = lower(m.from_email)
                 WHERE (m.flags & ?5) = 0
                   AND json_extract(s.summary_json, '$.context_token') = ?4
                   AND (
                       (
                           json_extract(s.summary_json, '$.llm_verdict') IS NULL
                           AND NOT EXISTS (
                               SELECT 1 FROM json_each(s.summary_json, '$.answers') u
                               WHERE u.value IN ('asks_you', 'asks_you_to_reply', 'they_promised_you', 'you_asked_them', 'you_promised')
                           )
                       )
                       OR (
                           json_extract(s.summary_json, '$.llm_verdict') IN ('asks_you_to_reply', 'asks_you')
                           AND json_extract(s.summary_json, '$.owner_authored') = 0
                       )
                   )
                   AND (
                       (
                           json_extract(s.summary_json, '$.owner_authored') = 0
                           AND EXISTS (
                               SELECT 1 FROM mail_assessments h
                               WHERE +h.account_id = m.account_id
                                 AND h.policy_version = ?6
                                 AND json_extract(h.assessment_json, '$.home') = 'messages'
                                 AND h.message_id = m.id
                                 AND h.input_revision = s.input_revision
                                 AND json_extract(h.assessment_json, '$.who') = 'person'
                           )
                       )
                       OR (
                           json_extract(s.summary_json, '$.owner_authored') = 1
                           AND EXISTS (
                               SELECT 1 FROM messages peer
                               CROSS JOIN mail_assessments h
                                 ON +h.account_id = peer.account_id
                                AND h.policy_version = ?6
                                AND json_extract(h.assessment_json, '$.home') = 'messages'
                                AND h.message_id = peer.id
                               WHERE peer.account_id = m.account_id
                                 AND peer.thread_id = m.thread_id
                                 AND (peer.flags & ?5) = 0
                                 AND json_extract(h.assessment_json, '$.who') = 'person'
                           )
                       )
                   )
             )
             SELECT sl.id,
                    sl.thread_id,
                    sl.input_revision,
                    sl.date,
                    sl.from_name,
                    sl.from_email,
                    sl.to_addrs,
                    sl.cc_addrs,
                    sl.subject,
                    sl.owner_sent_to,
                    sl.sender_inbound,
                    a.assessment_json
             FROM shortlist sl
             CROSS JOIN assessment_effective_thread_inputs i
               ON i.account_id = ?1
              AND i.thread_id = sl.thread_id
              AND i.effective_revision = sl.input_revision
             CROSS JOIN mail_assessments a
               ON a.message_id = sl.id
              AND +a.account_id = ?1
              AND a.policy_version = ?2
              AND a.input_revision = sl.input_revision
             WHERE json_extract(a.assessment_json, '$.pending_body') = 0
               AND (?8 IS NULL OR sl.date < ?8 OR (sl.date = ?8 AND sl.id > ?9))
               AND (
                   sl.llm_verdict IS NULL
                   OR NOT EXISTS (
                       SELECT 1
                       FROM json_each(a.assessment_json, '$.units') u,
                            json_each(u.value, '$.votes') v
                       WHERE json_extract(v.value, '$.rule') = 'llm:asks:v4'
                   )
               )
               AND (
                   sl.owner_authored = 1
                   OR (
                       json_extract(a.assessment_json, '$.facts.owner_replied_afterwards') = 0
                       AND json_extract(a.assessment_json, '$.facts.recipient_role') IN ('alone_to', 'shared_to')
                       AND EXISTS (
                           SELECT 1
                           FROM message_labels ml
                           JOIN labels l ON l.id = ml.label_id
                           WHERE ml.message_id = sl.id
                             AND (l.role = 'inbox' OR upper(l.provider_id) = 'INBOX')
                       )
                   )
               )
             ORDER BY sl.date DESC, sl.id
             LIMIT ?7";

/// Mail views need answers, not the authored/quoted source zones and audit
/// evidence retained by a full asks assessment. Keep those on detail reads.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AskSummary {
    pub message_id: MessageId,
    pub input_fingerprint: String,
    pub owner_authored: bool,
    pub context_token: String,
    pub answers: Vec<mxr_core::asks::AskAnswer>,
    #[serde(default)]
    pub llm_verdict: Option<mxr_core::asks::AskLlmVerdict>,
}

impl From<AskAssessment> for AskSummary {
    fn from(answer: AskAssessment) -> Self {
        Self {
            message_id: answer.message_id,
            input_fingerprint: answer.input_fingerprint,
            owner_authored: answer.facts.owner_authored,
            context_token: answer.context_token,
            answers: answer.units.into_iter().map(|unit| unit.answer).collect(),
            llm_verdict: answer.llm_verdict,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AsksLlmCandidate {
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub input_revision: i64,
    pub date: i64,
    pub from_name: Option<String>,
    pub from_email: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub subject: String,
    pub owner_sent_to: i64,
    pub sender_inbound: i64,
    pub assessment: AskAssessment,
}

type CachedBodies = HashMap<MessageId, (Option<String>, Option<String>, String)>;

#[derive(sqlx::FromRow)]
struct AsksLlmCandidateRow {
    id: String,
    thread_id: String,
    input_revision: i64,
    date: i64,
    from_name: Option<String>,
    from_email: String,
    to_addrs: String,
    cc_addrs: String,
    subject: String,
    owner_sent_to: i64,
    sender_inbound: i64,
    assessment_json: String,
}

impl super::Store {
    /// Full cached source parts for bounded asks batches. Desk snippets are
    /// intentionally truncated and cannot be the asks evidence boundary.
    pub async fn asks_source_bodies(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<CachedBodies, sqlx::Error> {
        let rows: Vec<(String, Option<String>, Option<String>, String)> = sqlx::query_as("SELECT b.message_id, b.text_plain, b.text_html, b.metadata_json FROM bodies b JOIN messages m ON m.id = b.message_id WHERE m.account_id = ?1 AND m.id IN (SELECT value FROM json_each(?2))")
            .bind(account.as_str()).bind(encode_json(&ids)?).fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(id, plain, html, metadata)| {
                Ok((crate::decode_id(&id)?, (plain, html, metadata)))
            })
            .collect()
    }

    /// Persist before projecting. The home batch acknowledges the dirty
    /// generations only after both facets have committed successfully.
    pub async fn save_asks_batch(
        &self,
        account: &AccountId,
        revisions: &HashMap<ThreadId, i64>,
        answers: &[AskAssessment],
    ) -> Result<bool, sqlx::Error> {
        if answers
            .iter()
            .any(|a| &a.account_id != account || a.policy_version != ASKS_POLICY_VERSION)
        {
            return Err(sqlx::Error::Protocol(
                "asks batch account or policy mismatch".into(),
            ));
        }
        let expected = encode_json(revisions)?;
        if answers.is_empty() {
            return Ok(!sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM json_each(?2) expected LEFT JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = expected.key WHERE COALESCE(i.effective_revision, -1) != expected.value)")
                .bind(account.as_str()).bind(&expected).fetch_one(self.reader()).await?);
        }
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let changed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM json_each(?2) expected LEFT JOIN assessment_effective_thread_inputs i ON i.account_id = ?1 AND i.thread_id = expected.key WHERE COALESCE(i.effective_revision, -1) != expected.value)")
            .bind(account.as_str()).bind(&expected).fetch_one(&mut *tx).await?;
        if changed {
            tx.rollback().await?;
            return Ok(false);
        }
        write_asks(&mut tx, account, &expected, answers).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// A bounded, read-only uncertainty projection. Placement uncertainty is
    /// a separate facet and never enters this selection.
    pub async fn uncertain_asks(
        &self,
        account: Option<&AccountId>,
    ) -> Result<Vec<UncertainAsk>, sqlx::Error> {
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let started_at = std::time::Instant::now();
        let rows: Vec<(String, String, Option<String>, String, i64, String)> =
            sqlx::query_as(UNCERTAIN_ASKS)
                .bind(account.map(AccountId::as_str))
                .bind(ASKS_POLICY_VERSION)
                .bind(context)
                .bind(i64::from(
                    (mxr_core::MessageFlags::SPAM | mxr_core::MessageFlags::TRASH).bits(),
                ))
                .fetch_all(self.reader())
                .await?;
        trace_query("asks.uncertain", started_at, rows.len());
        rows.into_iter()
            .map(|(thread, subject, name, email, date, json)| {
                Ok(UncertainAsk {
                    thread_id: crate::decode_id(&thread)?,
                    subject,
                    from: Address { name, email },
                    date: crate::decode_timestamp(date)?,
                    asks: decode_json(&json)?,
                })
            })
            .collect()
    }

    /// Both facets are read from one SQLite snapshot. Inbound homes without a
    /// current asks facet stay pending rather than mixing generations.
    pub async fn assessment_facets_for_messages(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<
        (
            HashMap<MessageId, mxr_core::assessment::MailAssessment>,
            HashMap<MessageId, AskSummary>,
        ),
        sqlx::Error,
    > {
        if ids.is_empty() {
            return Ok((HashMap::new(), HashMap::new()));
        }
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let inputs = self.change_feed().facet_inputs();
        let mut facets = self.facets.known(inputs, &context, account, ids);
        if ids.iter().any(|id| !facets.contains_key(id)) {
            let landed = self.facet_inputs_landed(FACETS_LAND_WAIT).await;
            if landed != Some(inputs) {
                facets.clear();
            }
            let missing: Vec<&MessageId> =
                ids.iter().filter(|id| !facets.contains_key(id)).collect();
            let read = self.read_facets(account, &context, &missing).await?;
            if let Some(landed) = landed {
                self.facets.remember(landed, &context, account, &read);
            }
            facets.extend(read);
        }
        let mut homes = HashMap::with_capacity(facets.len());
        let mut asks = HashMap::with_capacity(facets.len());
        for (id, facets) in facets {
            if let Some(home) = &facets.home {
                homes.insert(id.clone(), home.clone());
            }
            if let Some(answer) = &facets.asks {
                asks.insert(id, answer.clone());
            }
        }
        Ok((homes, asks))
    }

    async fn read_facets(
        &self,
        account: &AccountId,
        context: &str,
        ids: &[&MessageId],
    ) -> Result<HashMap<MessageId, Arc<MessageFacets>>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let mut read: HashMap<MessageId, MessageFacets> = ids
            .iter()
            .map(|id| ((*id).clone(), MessageFacets::default()))
            .collect();
        let mut found = 0;
        let mut tx = self.reader().begin().await?;
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let mut rows = sqlx::query_as::<_, (String, String)>(FACETS_FOR_MESSAGES)
                .bind(account.as_str())
                .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
                .bind(ASKS_POLICY_VERSION)
                .bind(encode_json(&chunk)?)
                .fetch(&mut *tx);
            while let Some((policy, json)) = rows.try_next().await? {
                found += 1;
                if policy == ASKS_POLICY_VERSION {
                    let answer: AskSummary = decode_json(&json)?;
                    if answer.context_token == context {
                        let id = answer.message_id.clone();
                        read.entry(id).or_default().asks = Some(answer);
                    }
                } else {
                    let answer: mxr_core::assessment::MailAssessment = decode_json(&json)?;
                    let id = answer.message_id.clone();
                    read.entry(id).or_default().home = Some(answer);
                }
            }
        }
        tx.commit().await?;
        trace_query("assessment.facets_for_messages", started_at, found);
        Ok(read
            .into_iter()
            .map(|(id, mut facets)| {
                if facets.asks.as_ref().is_none_or(|asks| asks.owner_authored) {
                    facets.home = None;
                }
                (id, Arc::new(facets))
            })
            .collect())
    }

    pub fn evict_facets(&self) {
        self.facets.clear();
    }

    pub async fn prior_assessment_facets_for_messages(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<
        (
            HashMap<MessageId, mxr_core::assessment::MailAssessment>,
            HashMap<MessageId, AskSummary>,
        ),
        sqlx::Error,
    > {
        if ids.is_empty() {
            return Ok((HashMap::new(), HashMap::new()));
        }
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let started_at = std::time::Instant::now();
        let mut homes_by_id: HashMap<MessageId, (i64, mxr_core::assessment::MailAssessment)> =
            HashMap::new();
        let mut asks_by_id: HashMap<MessageId, (i64, AskSummary)> = HashMap::new();
        let mut found = 0;
        let mut tx = self.reader().begin().await?;
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let mut rows = sqlx::query_as::<_, (String, i64, String)>(PRIOR_FACETS_FOR_MESSAGES)
                .bind(account.as_str())
                .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
                .bind(ASKS_POLICY_VERSION)
                .bind(encode_json(&chunk)?)
                .fetch(&mut *tx);
            while let Some((policy, revision, json)) = rows.try_next().await? {
                found += 1;
                if policy == ASKS_POLICY_VERSION {
                    let answer: AskSummary = decode_json(&json)?;
                    if answer.context_token == context {
                        asks_by_id.insert(answer.message_id.clone(), (revision, answer));
                    }
                } else {
                    let answer: mxr_core::assessment::MailAssessment = decode_json(&json)?;
                    homes_by_id.insert(answer.message_id.clone(), (revision, answer));
                }
            }
        }
        tx.commit().await?;
        trace_query("assessment.prior_facets_for_messages", started_at, found);

        let mut homes = HashMap::new();
        let mut asks = HashMap::new();
        for (id, (asks_rev, answer)) in asks_by_id {
            if answer.owner_authored {
                asks.insert(id, answer);
            } else if let Some((home_rev, home)) = homes_by_id.remove(&id) {
                if home_rev == asks_rev {
                    homes.insert(id.clone(), home);
                    asks.insert(id, answer);
                }
            }
        }
        Ok((homes, asks))
    }

    /// [`Self::asks_for_messages`] reduced to what to-do freshness reads. A
    /// full assessment is about 23 KB; a to-do list holds hundreds of them.
    pub async fn ask_freshness_for_messages(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<HashMap<MessageId, AskFreshness>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let mut out = HashMap::new();
        let mut tx = self.reader().begin().await?;
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let mut rows = sqlx::query_as::<_, (String, Option<String>, Option<bool>, String)>(
                ASK_FRESHNESS_FOR_MESSAGES,
            )
            .bind(account.as_str())
            .bind(ASKS_POLICY_VERSION)
            .bind(encode_json(&chunk)?)
            .fetch(&mut *tx);
            while let Some((id, fingerprint, pending_body, token)) = rows.try_next().await? {
                if token != context {
                    continue;
                }
                if let (Ok(message_id), Some(input_fingerprint), Some(pending_body)) =
                    (id.parse::<MessageId>(), fingerprint, pending_body)
                {
                    out.insert(
                        message_id,
                        AskFreshness {
                            input_fingerprint,
                            pending_body,
                        },
                    );
                }
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Delete up to `limit` asks answers from earlier policies, walking keys
    /// after `after`. An answer goes only once its message has a current answer
    /// with nothing left to project: until then the current policy may still
    /// carry identities forward from it. Returns the rows deleted and the key
    /// to continue from, or `None` once the walk is done.
    pub async fn prune_superseded_asks(
        &self,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Result<(u64, Option<(String, String)>), sqlx::Error> {
        if after.is_none() {
            let has_superseded: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM accounts a
                    WHERE EXISTS (
                        SELECT 1 FROM mail_assessments m
                        WHERE m.account_id = a.id
                          AND m.policy_version >= 'asks-r2c-'
                          AND m.policy_version < ?1
                    ) OR EXISTS (
                        SELECT 1 FROM mail_assessments m
                        WHERE m.account_id = a.id
                          AND m.policy_version > ?1
                          AND m.policy_version < 'asks-r2c.'
                    )
                )",
            )
            .bind(ASKS_POLICY_VERSION)
            .fetch_one(self.reader())
            .await?;
            if !has_superseded {
                return Ok((0, None));
            }
        }
        let (after_message, after_policy) = after.unwrap_or_default();
        let candidates: Vec<(String, String)> = sqlx::query_as(
            "SELECT message_id, policy_version FROM mail_assessments
             WHERE (message_id, policy_version) > (?1, ?2)
               AND policy_version LIKE 'asks-r2c-%' AND policy_version != ?3
             ORDER BY message_id, policy_version LIMIT ?4",
        )
        .bind(&after_message)
        .bind(&after_policy)
        .bind(ASKS_POLICY_VERSION)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        let Some(next) = candidates.last().cloned() else {
            return Ok((0, None));
        };
        let deleted = sqlx::query(
            "DELETE FROM mail_assessments
             WHERE (message_id, policy_version) IN (
                 SELECT json_extract(value, '$[0]'), json_extract(value, '$[1]') FROM json_each(?1))
               AND policy_version != ?2
               AND EXISTS (SELECT 1 FROM mail_assessments current
                   WHERE current.message_id = mail_assessments.message_id
                     AND current.account_id = mail_assessments.account_id
                     AND current.policy_version = ?2)
               AND NOT EXISTS (SELECT 1 FROM asks_projection_outbox pending
                   WHERE pending.message_id = mail_assessments.message_id)",
        )
        .bind(encode_json(&candidates)?)
        .bind(ASKS_POLICY_VERSION)
        .execute(self.writer())
        .await?
        .rows_affected();
        Ok((deleted, Some(next)))
    }

    /// Missing or stale asks are pending. Reading never judges or repairs.
    pub async fn asks_for_messages(
        &self,
        account: &AccountId,
        ids: &[MessageId],
    ) -> Result<HashMap<MessageId, AskAssessment>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let mut answers = HashMap::new();
        let mut tx = self.reader().begin().await?;
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let mut rows = sqlx::query_scalar::<_, String>(ASKS_FOR_MESSAGES)
                .bind(account.as_str())
                .bind(ASKS_POLICY_VERSION)
                .bind(encode_json(&chunk)?)
                .fetch(&mut *tx);
            while let Some(json) = rows.try_next().await? {
                let answer: AskAssessment = decode_json(&json)?;
                if answer.context_token == context {
                    answers.insert(answer.message_id.clone(), answer);
                }
            }
        }
        tx.commit().await?;
        Ok(answers)
    }

    pub async fn list_asks_llm_candidates(
        &self,
        account: &AccountId,
        since: chrono::DateTime<chrono::Utc>,
        limit: u32,
        before: Option<(i64, &MessageId)>,
    ) -> Result<Vec<AsksLlmCandidate>, sqlx::Error> {
        let context = asks_context_token().map_err(sqlx::Error::Io)?;
        let started_at = std::time::Instant::now();
        let rows: Vec<AsksLlmCandidateRow> = sqlx::query_as(ASKS_LLM_CANDIDATES)
            .bind(account.as_str())
            .bind(ASKS_POLICY_VERSION)
            .bind(since.timestamp())
            .bind(&context)
            .bind(i64::from(
                (mxr_core::MessageFlags::SPAM | mxr_core::MessageFlags::TRASH).bits(),
            ))
            .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
            .bind(i64::from(limit))
            .bind(before.map(|(date, _)| date))
            .bind(before.map(|(_, id)| id.as_str()))
            .fetch_all(self.reader())
            .await?;
        trace_query("asks.llm_candidates", started_at, rows.len());
        rows.into_iter()
            .map(|row| {
                Ok(AsksLlmCandidate {
                    message_id: crate::decode_id(&row.id)?,
                    thread_id: crate::decode_id(&row.thread_id)?,
                    input_revision: row.input_revision,
                    date: row.date,
                    from_name: row.from_name,
                    from_email: row.from_email,
                    to_addrs: row.to_addrs,
                    cc_addrs: row.cc_addrs,
                    subject: row.subject,
                    owner_sent_to: row.owner_sent_to,
                    sender_inbound: row.sender_inbound,
                    assessment: decode_json(&row.assessment_json)?,
                })
            })
            .collect()
    }

    pub async fn save_asks_llm_enrichment(
        &self,
        account: &AccountId,
        thread_id: &ThreadId,
        expected_revision: i64,
        expected_fingerprint: &str,
        answer: &AskAssessment,
    ) -> Result<bool, sqlx::Error> {
        if &answer.account_id != account || answer.policy_version != ASKS_POLICY_VERSION {
            return Err(sqlx::Error::Protocol(
                "asks enrichment account or policy mismatch".into(),
            ));
        }
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let current_revision: Option<i64> = sqlx::query_scalar(
            "SELECT effective_revision FROM assessment_effective_thread_inputs WHERE account_id = ?1 AND thread_id = ?2",
        )
        .bind(account.as_str())
        .bind(thread_id.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        if current_revision != Some(expected_revision) {
            tx.rollback().await?;
            return Ok(false);
        }
        let written = sqlx::query(
            "UPDATE mail_assessments
             SET assessment_json = ?5
             WHERE message_id = ?1
               AND account_id = ?2
               AND policy_version = ?3
               AND input_revision = ?4
               AND input_fingerprint = ?6
               AND (
                   json_extract(assessment_json, '$.llm_verdict') IS NULL
                   OR (
                       json_extract(assessment_json, '$.llm_verdict') IN ('asks_you_to_reply', 'asks_you')
                       AND NOT EXISTS (
                           SELECT 1
                           FROM json_each(assessment_json, '$.units') u,
                                json_each(u.value, '$.votes') v
                           WHERE json_extract(v.value, '$.rule') = 'llm:asks:v4'
                       )
                   )
               )",
        )
        .bind(answer.message_id.as_str())
        .bind(account.as_str())
        .bind(ASKS_POLICY_VERSION)
        .bind(expected_revision)
        .bind(encode_json(answer)?)
        .bind(expected_fingerprint)
        .execute(&mut *tx)
        .await?;
        if written.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO asks_projection_outbox(message_id, account_id, input_revision, input_fingerprint, context_token)
             SELECT message_id, account_id, input_revision, input_fingerprint, ?3
             FROM mail_assessments
             WHERE message_id = ?1 AND policy_version = ?2
             ON CONFLICT(message_id) DO UPDATE SET
               input_revision = excluded.input_revision,
               input_fingerprint = excluded.input_fingerprint,
               context_token = excluded.context_token",
        )
        .bind(answer.message_id.as_str())
        .bind(ASKS_POLICY_VERSION)
        .bind(&answer.context_token)
        .execute(&mut *tx)
        .await?;
        crate::asks_commitments::write(&mut tx, answer).await?;
        tx.commit().await?;
        self.change_feed().record();
        Ok(true)
    }
}

#[cfg(test)]
mod lookup_tests;
#[cfg(test)]
mod tests;

/// Date interpretation depends on the zone's rules, including future DST,
/// rather than only its offset at the message date. Hash the actual local
/// tzfile and any process override; failure leaves asks explicitly pending.
pub fn asks_context_token() -> Result<String, std::io::Error> {
    Ok(crate::AsksTimezone::resolve()?.token().to_string())
}

pub(crate) async fn write_asks(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    account: &AccountId,
    expected: &str,
    answers: &[AskAssessment],
) -> Result<(), sqlx::Error> {
    if answers
        .iter()
        .any(|a| &a.account_id != account || a.policy_version != ASKS_POLICY_VERSION)
    {
        return Err(sqlx::Error::Protocol(
            "asks batch account or policy mismatch".into(),
        ));
    }
    for answer in answers {
        let valid: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages m JOIN json_each(?3) expected ON expected.key = m.thread_id WHERE m.id = ?1 AND m.account_id = ?2)")
                .bind(answer.message_id.as_str()).bind(account.as_str()).bind(expected).fetch_one(&mut **tx).await?;
        if !valid {
            return Err(sqlx::Error::Protocol(
                "asks message is outside the observed threads".into(),
            ));
        }
        let written = sqlx::query("INSERT INTO mail_assessments (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
                SELECT m.id, m.account_id, ?3, ?4, expected.value, ?5 FROM messages m JOIN json_each(?6) expected ON expected.key = m.thread_id WHERE m.id = ?1 AND m.account_id = ?2
                ON CONFLICT(message_id, policy_version) DO UPDATE SET input_fingerprint = excluded.input_fingerprint, input_revision = excluded.input_revision, assessment_json = excluded.assessment_json
                WHERE mail_assessments.input_fingerprint != excluded.input_fingerprint OR mail_assessments.input_revision != excluded.input_revision")
                .bind(answer.message_id.as_str()).bind(account.as_str()).bind(ASKS_POLICY_VERSION)
                .bind(&answer.input_fingerprint).bind(encode_json(answer)?).bind(expected)
                .execute(&mut **tx).await?;
        if written.rows_affected() > 0 {
            sqlx::query("INSERT INTO asks_projection_outbox(message_id, account_id, input_revision, input_fingerprint, context_token) SELECT message_id, account_id, input_revision, input_fingerprint, ?3 FROM mail_assessments WHERE message_id = ?1 AND policy_version = ?2 ON CONFLICT(message_id) DO UPDATE SET input_revision = excluded.input_revision, input_fingerprint = excluded.input_fingerprint, context_token = excluded.context_token")
                .bind(answer.message_id.as_str()).bind(ASKS_POLICY_VERSION).bind(&answer.context_token).execute(&mut **tx).await?;
        }
        crate::asks_commitments::write(tx, answer).await?;
    }
    Ok(())
}
