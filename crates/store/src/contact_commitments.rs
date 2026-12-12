use crate::commitment_date_source::{is_actionable_date, ByWhenSource};
use crate::{decode_id, decode_optional_timestamp, decode_timestamp};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use sqlx::Row;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitmentDirection {
    Yours,
    Theirs,
}

impl CommitmentDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yours => "yours",
            Self::Theirs => "theirs",
        }
    }

    fn from_str(value: &str) -> Self {
        match value {
            "theirs" => Self::Theirs,
            _ => Self::Yours,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitmentStatus {
    Open,
    Resolved,
    Expired,
}

impl CommitmentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Expired => "expired",
        }
    }

    fn from_str(value: &str) -> Self {
        match value {
            "resolved" => Self::Resolved,
            "expired" => Self::Expired,
            _ => Self::Open,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContactCommitmentRecord {
    pub id: String,
    pub account_id: AccountId,
    pub email: String,
    pub thread_id: ThreadId,
    pub direction: CommitmentDirection,
    pub status: CommitmentStatus,
    pub who_owes: String,
    pub what: String,
    pub by_when: Option<DateTime<Utc>>,
    /// Where `by_when` came from. `None` when there is no date, or when the
    /// row predates provenance; either way the date is not acted on.
    pub by_when_source: Option<ByWhenSource>,
    pub evidence_msg_id: MessageId,
    pub extracted_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

impl ContactCommitmentRecord {
    /// The date mxr may act on (desk due rows, to-do due dates): `by_when`
    /// only when its source is the email's words or the user. This is the one
    /// place the rule lives for code; queries use `ACTIONABLE_BY_WHEN_SQL`.
    pub fn actionable_by_when(&self) -> Option<DateTime<Utc>> {
        self.by_when
            .filter(|_| is_actionable_date(self.by_when_source))
    }

    /// A date is on the row that mxr does not act on. Shown as "date
    /// unverified" wherever the date is shown.
    pub fn date_unverified(&self) -> bool {
        self.by_when.is_some() && self.actionable_by_when().is_none()
    }

    /// The source as stored: a source without a date means nothing.
    fn stored_source(&self) -> Option<&'static str> {
        self.by_when
            .and(self.by_when_source)
            .map(ByWhenSource::as_str)
    }
}

impl super::Store {
    pub async fn upsert_contact_commitment(
        &self,
        record: &ContactCommitmentRecord,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"INSERT INTO contact_commitments
               (id, account_id, email, thread_id, direction, status, who_owes, what,
                by_when, by_when_source, evidence_msg_id, extracted_at, resolved_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT(account_id, email, thread_id, direction, what, evidence_msg_id)
               DO UPDATE SET status = excluded.status, resolved_at = excluded.resolved_at"#,
        )
        .bind(&record.id)
        .bind(record.account_id.as_str())
        .bind(&record.email)
        .bind(record.thread_id.as_str())
        .bind(record.direction.as_str())
        .bind(record.status.as_str())
        .bind(&record.who_owes)
        .bind(&record.what)
        .bind(record.by_when.map(|value| value.timestamp()))
        .bind(record.stored_source())
        .bind(record.evidence_msg_id.as_str())
        .bind(record.extracted_at.timestamp())
        .bind(record.resolved_at.map(|value| value.timestamp()))
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn contact_commitment_exists(
        &self,
        account_id: &AccountId,
        email: &str,
        thread_id: &ThreadId,
        direction: CommitmentDirection,
        what: &str,
    ) -> Result<bool, sqlx::Error> {
        let row: Option<i64> = sqlx::query_scalar(
            r#"SELECT 1 FROM contact_commitments
               WHERE account_id = ?
                 AND email = ? COLLATE NOCASE
                 AND thread_id = ?
                 AND direction = ?
                 AND LOWER(what) = LOWER(?)
               LIMIT 1"#,
        )
        .bind(account_id.as_str())
        .bind(email)
        .bind(thread_id.as_str())
        .bind(direction.as_str())
        .bind(what)
        .fetch_optional(self.reader())
        .await?;
        Ok(row.is_some())
    }

    pub async fn expire_stale_contact_commitments(
        &self,
        account_id: &AccountId,
        email: &str,
        cutoff: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            r#"UPDATE contact_commitments
               SET status = 'expired'
               WHERE account_id = ?
                 AND email = ? COLLATE NOCASE
                 AND status = 'open'
                 AND EXISTS (
                   SELECT 1 FROM messages evidence
                   WHERE evidence.id = contact_commitments.evidence_msg_id
                     AND evidence.date < ?
                 )
                 AND NOT EXISTS (
                   SELECT 1
                   FROM messages evidence
                   JOIN messages reply
                     ON reply.account_id = contact_commitments.account_id
                    AND reply.thread_id = contact_commitments.thread_id
                    AND reply.date > evidence.date
                   WHERE evidence.id = contact_commitments.evidence_msg_id
                 )"#,
        )
        .bind(account_id.as_str())
        .bind(email)
        .bind(cutoff.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn list_contact_commitments(
        &self,
        account_id: &AccountId,
        email: Option<&str>,
        status: Option<CommitmentStatus>,
    ) -> Result<Vec<ContactCommitmentRecord>, sqlx::Error> {
        self.contact_commitments_where(account_id, email, status, None)
            .await
    }

    /// Own, open commitments with an actionable date inside the desk's
    /// inclusive window. Apply this cheap selection before validating active
    /// evidence, rather than validating and loading every open commitment.
    pub async fn desk_due_commitments(
        &self,
        account_id: &AccountId,
        floor: DateTime<Utc>,
        horizon: DateTime<Utc>,
    ) -> Result<Vec<ContactCommitmentRecord>, sqlx::Error> {
        self.contact_commitments_where(
            account_id,
            None,
            Some(CommitmentStatus::Open),
            Some((floor, horizon)),
        )
        .await
    }

    async fn contact_commitments_where(
        &self,
        account_id: &AccountId,
        email: Option<&str>,
        status: Option<CommitmentStatus>,
        due_window: Option<(DateTime<Utc>, DateTime<Utc>)>,
    ) -> Result<Vec<ContactCommitmentRecord>, sqlx::Error> {
        let mut sql = String::from(
            r#"SELECT id, account_id, email, thread_id, direction, status, who_owes, what,
                      by_when, by_when_source, evidence_msg_id, extracted_at, resolved_at
               FROM contact_commitments WHERE account_id = ?"#,
        );
        if email.is_some() {
            sql.push_str(" AND email = ? COLLATE NOCASE");
        }
        if status.is_some() {
            sql.push_str(" AND status = ?");
        }
        if due_window.is_some() {
            sql.push_str(" AND direction = 'yours' AND by_when >= ? AND by_when <= ? AND ");
            sql.push_str(crate::commitment_date_source::ACTIONABLE_BY_WHEN_SQL);
        }
        if status == Some(CommitmentStatus::Open) {
            sql.push_str(" AND (direction != 'yours' OR NOT EXISTS (SELECT 1 FROM todos t WHERE t.account_id = contact_commitments.account_id AND t.source_message_id = contact_commitments.evidence_msg_id AND t.reason = contact_commitments.what AND t.state IN ('done', 'dismissed'))) AND (status != 'open' OR (id GLOB evidence_msg_id || '::????????-????-????-????-????????????' OR id GLOB evidence_msg_id || '::promise::?*' OR by_when_source = 'user') AND NOT EXISTS (SELECT 1 FROM messages evidence WHERE evidence.id = contact_commitments.evidence_msg_id AND evidence.account_id != contact_commitments.account_id) OR (id LIKE 'ask_%' AND EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id = a.message_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id WHERE a.account_id = contact_commitments.account_id AND a.message_id = contact_commitments.evidence_msg_id AND a.policy_version = ? AND a.input_revision = i.effective_revision AND json_extract(a.assessment_json, '$.context_token') = ?)))");
        }
        sql.push_str(" ORDER BY extracted_at DESC");
        let mut query =
            sqlx::query(sqlx::AssertSqlSafe(sql.as_str())).bind(account_id.as_str().clone());
        if let Some(email) = email {
            query = query.bind(email.to_string());
        }
        if let Some(status) = status {
            query = query.bind(status.as_str().to_string());
        }
        if let Some((floor, horizon)) = due_window {
            query = query.bind(floor.timestamp()).bind(horizon.timestamp());
        }
        if status == Some(CommitmentStatus::Open) {
            query = query
                .bind(mxr_core::asks::ASKS_POLICY_VERSION)
                .bind(crate::asks_context_token().map_err(sqlx::Error::Io)?);
        }
        let rows = query.fetch_all(self.reader()).await?;
        rows.into_iter().map(row_to_commitment).collect()
    }

    /// Open commitments recorded against one thread, both directions,
    /// soonest due first (undated last).
    pub async fn list_open_thread_commitments(
        &self,
        account_id: &AccountId,
        thread_id: &ThreadId,
    ) -> Result<Vec<ContactCommitmentRecord>, sqlx::Error> {
        let rows = sqlx::query("SELECT id, account_id, email, thread_id, direction, status, who_owes, what, by_when, by_when_source, evidence_msg_id, extracted_at, resolved_at FROM contact_commitments WHERE account_id = ? AND thread_id = ? AND status = 'open' ORDER BY by_when IS NULL, by_when, extracted_at DESC")
            .bind(account_id.as_str()).bind(thread_id.as_str()).fetch_all(self.reader()).await?;
        rows.into_iter().map(row_to_commitment).collect()
    }

    /// Keep a promise the user accepted from a message they sent. Unlike
    /// `upsert_contact_commitment`, recording the same promise again moves
    /// its due date and reopens it: the user's latest answer wins. Returns
    /// the stored row's id, which is the existing one on a repeat.
    pub async fn record_own_promise(
        &self,
        record: &ContactCommitmentRecord,
    ) -> Result<String, sqlx::Error> {
        sqlx::query_scalar(
            r#"INSERT INTO contact_commitments
               (id, account_id, email, thread_id, direction, status, who_owes, what,
                by_when, by_when_source, evidence_msg_id, extracted_at, resolved_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)
               ON CONFLICT(account_id, email, thread_id, direction, what, evidence_msg_id)
               DO UPDATE SET by_when = excluded.by_when,
                             by_when_source = excluded.by_when_source,
                             status = 'open', resolved_at = NULL
               RETURNING id"#,
        )
        .bind(&record.id)
        .bind(record.account_id.as_str())
        .bind(&record.email)
        .bind(record.thread_id.as_str())
        .bind(record.direction.as_str())
        .bind(CommitmentStatus::Open.as_str())
        .bind(&record.who_owes)
        .bind(&record.what)
        .bind(record.by_when.map(|value| value.timestamp()))
        .bind(record.by_when.map(|_| ByWhenSource::User.as_str()))
        .bind(record.evidence_msg_id.as_str())
        .bind(record.extracted_at.timestamp())
        .fetch_one(self.writer())
        .await
    }

    pub async fn resolve_contact_commitment(&self, id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE contact_commitments SET status = 'resolved', resolved_at = ? WHERE id = ?",
        )
        .bind(chrono::Utc::now().timestamp())
        .bind(id)
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn get_contact_commitment(
        &self,
        id: &str,
    ) -> Result<Option<ContactCommitmentRecord>, sqlx::Error> {
        let row = sqlx::query(
            r#"SELECT id, account_id, email, thread_id, direction, status, who_owes, what,
                      by_when, by_when_source, evidence_msg_id, extracted_at, resolved_at
               FROM contact_commitments WHERE id = ?"#,
        )
        .bind(id)
        .fetch_optional(self.reader())
        .await?;
        row.map(row_to_commitment).transpose()
    }

    /// Resolve a commitment only if it belongs to `account_id`.
    pub async fn resolve_account_commitment(
        &self,
        account_id: &AccountId,
        id: &str,
    ) -> Result<bool, sqlx::Error> {
        self.set_contact_commitment_status(
            account_id,
            id,
            CommitmentStatus::Resolved,
            Some(Utc::now()),
        )
        .await
    }

    pub async fn undo_ticked_commitment(
        &self,
        prior: &crate::CommitmentPrior,
        ticked_at: Option<i64>,
        applied_at: i64,
    ) -> Result<bool, sqlx::Error> {
        let changed = sqlx::query(
            "UPDATE contact_commitments SET status = ?1, resolved_at = ?2
             WHERE id = ?3 AND account_id = ?4 AND status = 'resolved'
               AND (resolved_at = ?5 OR (?5 IS NULL AND resolved_at <= ?6))",
        )
        .bind(prior.status.as_str())
        .bind(prior.resolved_at.map(|at| at.timestamp()))
        .bind(&prior.id)
        .bind(prior.account_id.as_str())
        .bind(ticked_at)
        .bind(applied_at)
        .execute(self.writer())
        .await?;
        Ok(changed.rows_affected() > 0)
    }

    /// Set a commitment's status in one account; for undo, back as it was.
    pub async fn set_contact_commitment_status(
        &self,
        account_id: &AccountId,
        id: &str,
        status: CommitmentStatus,
        resolved_at: Option<DateTime<Utc>>,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE contact_commitments SET status = ?, resolved_at = ?
             WHERE id = ? AND account_id = ?",
        )
        .bind(status.as_str())
        .bind(resolved_at.map(|at| at.timestamp()))
        .bind(id)
        .bind(account_id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() > 0)
    }
}

pub(crate) fn row_to_commitment(
    row: sqlx::sqlite::SqliteRow,
) -> Result<ContactCommitmentRecord, sqlx::Error> {
    Ok(ContactCommitmentRecord {
        id: row.get("id"),
        account_id: decode_id(row.get::<String, _>("account_id").as_str())?,
        email: row.get("email"),
        thread_id: decode_id(row.get::<String, _>("thread_id").as_str())?,
        direction: CommitmentDirection::from_str(row.get::<String, _>("direction").as_str()),
        status: CommitmentStatus::from_str(row.get::<String, _>("status").as_str()),
        who_owes: row.get("who_owes"),
        what: row.get("what"),
        by_when: decode_optional_timestamp(row.get("by_when"))?,
        by_when_source: row
            .get::<Option<String>, _>("by_when_source")
            .as_deref()
            .and_then(ByWhenSource::parse),
        evidence_msg_id: decode_id(row.get::<String, _>("evidence_msg_id").as_str())?,
        extracted_at: decode_timestamp(row.get("extracted_at"))?,
        resolved_at: decode_optional_timestamp(row.get("resolved_at"))?,
    })
}
