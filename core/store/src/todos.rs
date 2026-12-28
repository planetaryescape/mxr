//! Todos rows: one per thing the user has to act on, with a date.
//!
//! The store keeps rows and claims; what a row means (kinds, lead times,
//! windows, the first run) lives in the `mxr-todo` crate, which calls these
//! primitives, as `deliveries` does. Queries are unchecked (`sqlx::query`)
//! so the table needs no offline cache entry.
//!
//! Upserts use `ON CONFLICT(account_id, dedup_key)`, never `INSERT OR REPLACE`.

use std::cmp::Ordering;

use crate::{decode_id, decode_optional_timestamp, decode_timestamp, in_list, in_list_after_first};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoState {
    Open,
    Done,
    Dismissed,
    Expired,
}

impl TodoState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
            Self::Dismissed => "dismissed",
            Self::Expired => "expired",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "open" => Self::Open,
            "done" => Self::Done,
            "dismissed" => Self::Dismissed,
            "expired" => Self::Expired,
            _ => return None,
        })
    }
}

/// Where a row sits in the first run's one-time catch-up batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoCatchup {
    /// In the batch, waiting for keep or let go.
    Pending,
    Kept,
    LetGo,
    /// Found for the batch after it was full; expired with a count.
    Overflow,
}

impl TodoCatchup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Kept => "kept",
            Self::LetGo => "let_go",
            Self::Overflow => "overflow",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "kept" => Self::Kept,
            "let_go" => Self::LetGo,
            "overflow" => Self::Overflow,
            _ => return None,
        })
    }
}

/// A row of the `todos` table. Kinds, verbs and sources are plain strings
/// here; their vocabulary lives in `mxr-todo`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TodoRecord {
    pub id: String,
    pub account_id: AccountId,
    pub thread_id: Option<ThreadId>,
    pub source_message_id: Option<MessageId>,
    pub source_date: Option<DateTime<Utc>>,
    /// When the source email most recently left the inbox through a provider
    /// sync, and is still out; `None` when mxr filed it or it came back.
    pub source_filed_at: Option<DateTime<Utc>>,
    /// The source email is unread; `None` when the row has no source email.
    pub source_unread: Option<bool>,
    pub source_subject: Option<String>,
    pub kind: String,
    pub verb: String,
    pub doc_type: Option<String>,
    pub title: String,
    pub counterparty: Option<String>,
    pub sender_domain: Option<String>,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
    pub due_at: Option<DateTime<Utc>>,
    pub due_words: Option<String>,
    pub act_by_at: Option<DateTime<Utc>>,
    pub surface_at: Option<DateTime<Utc>>,
    pub scheduled_for: Option<DateTime<Utc>>,
    pub action_url: Option<String>,
    pub action_domain: Option<String>,
    pub relevant_until: Option<DateTime<Utc>>,
    pub window_source: Option<String>,
    pub state: TodoState,
    pub expired_at: Option<DateTime<Utc>>,
    pub expired_at_birth: bool,
    pub catchup: Option<TodoCatchup>,
    pub looks_done_message_id: Option<MessageId>,
    pub looks_done_reason: Option<String>,
    pub origin: String,
    pub reason: String,
    /// JSON object: field name to its provenance.
    pub field_sources: String,
    pub user_edited: bool,
    pub commitment_id: Option<String>,
    pub rules_version: i64,
    pub dedup_key: String,
    pub surfaced_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub done_at: Option<DateTime<Utc>>,
    pub dismissed_at: Option<DateTime<Utc>>,
}

impl TodoRecord {
    pub fn has_stored_asks(&self) -> bool {
        serde_json::from_str::<serde_json::Value>(&self.field_sources)
            .ok()
            .is_some_and(|fields| fields.get("asks_fingerprint").is_some())
    }

    /// Made or touched by the user: never expires, never rewritten by a
    /// re-run, and survives its email's deletion. The SQL side is
    /// `todo_untouched_sql!` (a schedule alone still takes newer evidence).
    pub fn user_touched(&self) -> bool {
        self.user_edited
            || matches!(self.origin.as_str(), "manual" | "handoff")
            || self.scheduled_for.is_some()
    }
}

/// What an upsert did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TodoUpsert {
    /// A new row, in the state the caller placed it.
    Inserted { id: String, state: TodoState },
    /// An existing row took the newer evidence.
    Updated { id: String, reopened: bool },
    /// An existing row kept what it had: older evidence, or the user
    /// touched it.
    Unchanged,
}

/// An expired row reopens when newer evidence is still in its window,
/// unless the user let it go in the catch-up.
const REOPENS: &str = "todos.state = 'expired' AND excluded.state = 'open'
    AND COALESCE(todos.catchup, '') <> 'let_go'";

pub(crate) const COLUMNS: &str =
    "id, account_id, thread_id, source_message_id, source_date, kind, verb,
    doc_type, title, counterparty, sender_domain, amount_minor, currency, due_at, due_words,
    act_by_at, surface_at, scheduled_for, action_url, action_domain, relevant_until, window_source, state, expired_at, expired_at_birth, catchup,
    looks_done_message_id, looks_done_reason, origin, reason, field_sources, user_edited,
    commitment_id, rules_version, dedup_key, surfaced_at, created_at, updated_at, done_at,
    dismissed_at";

/// `COLUMNS` plus the derived state of the source email.
///
/// Read-only rows select this; inserts keep using `COLUMNS`, because the
/// filed time and the unread flag are evidence, not columns to write. A
/// sync that removes the inbox label is the source of the filed time;
/// subsequent local inbox transitions supersede it. Keep the condition
/// aligned with `message_events::EXTERNAL_FILING`. The message must still
/// be out of the inbox, so an undo or external unarchive clears the marker.
/// The unread flag is the message's own read state, not the row's attention
/// state: the daemon derives that from `mode_row_seen` (D190).
pub(crate) const SELECT_COLUMNS: &str = "id, account_id, thread_id, source_message_id, source_date, kind, verb,
    doc_type, title, counterparty, sender_domain, amount_minor, currency, due_at, due_words,
    act_by_at, surface_at, scheduled_for, action_url, action_domain, relevant_until, window_source, state, expired_at, expired_at_birth, catchup,
    looks_done_message_id, looks_done_reason, origin, reason, field_sources, user_edited,
    commitment_id, rules_version, dedup_key, surfaced_at, created_at, updated_at, done_at,
    dismissed_at,
    (SELECT MAX(e.occurred_at)
       FROM message_events e
       JOIN labels l ON l.id = e.label_id
      WHERE e.message_id = todos.source_message_id
        AND UPPER(l.provider_id) = 'INBOX'
        AND e.event_type IN ('unlabeled', 'archived')
        AND e.source = 'sync'
        AND NOT EXISTS (
            SELECT 1 FROM message_events newer
            WHERE newer.message_id=e.message_id AND newer.label_id=e.label_id
              AND newer.id>e.id
              AND newer.event_type IN ('labeled','unlabeled','archived','unarchived')
        )
        AND NOT EXISTS (
            SELECT 1 FROM message_labels ml
             WHERE ml.message_id = e.message_id AND ml.label_id = l.id
        )
    ) AS source_filed_at,
    (SELECT CASE WHEN (m.flags & 1) = 0 THEN 1 ELSE 0 END
       FROM messages m
      WHERE m.id = todos.source_message_id) AS source_unread,
    (SELECT NULLIF(TRIM(m.subject), '')
       FROM messages m
      WHERE m.id = todos.source_message_id) AS source_subject";

/// Open rows the sweep may expire: detected, untouched, and not a bill or
/// promise, which stay "was due" until the user acts (D117).
const EXPIRABLE: &str = concat!(
    "state = 'open' AND COALESCE(catchup, '') <> 'pending' AND ",
    todo_untouched_sql!(""),
    " AND scheduled_for IS NULL AND kind NOT IN ('bill', 'payment_failed', 'promise')"
);
const UNTOUCHED_EXISTING: &str = todo_untouched_sql!("todos.");

fn ts(value: Option<DateTime<Utc>>) -> Option<i64> {
    value.map(|value| value.timestamp())
}

fn optional_id<T>(value: Option<String>) -> Result<Option<T>, sqlx::Error>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    value.as_deref().map(decode_id).transpose()
}

pub(crate) fn row_to_todo(row: &SqliteRow) -> Result<TodoRecord, sqlx::Error> {
    let state: String = row.try_get("state")?;
    let catchup: Option<String> = row.try_get("catchup")?;
    Ok(TodoRecord {
        id: row.try_get("id")?,
        account_id: decode_id(&row.try_get::<String, _>("account_id")?)?,
        thread_id: optional_id(row.try_get("thread_id")?)?,
        source_message_id: optional_id(row.try_get("source_message_id")?)?,
        source_date: decode_optional_timestamp(row.try_get("source_date")?)?,
        source_filed_at: decode_optional_timestamp(
            row.try_get::<Option<i64>, _>("source_filed_at")
                .unwrap_or(None),
        )?,
        source_unread: row
            .try_get::<Option<i64>, _>("source_unread")
            .unwrap_or(None)
            .map(|flags| flags != 0),
        source_subject: row.try_get("source_subject").unwrap_or(None),
        kind: row.try_get("kind")?,
        verb: row.try_get("verb")?,
        doc_type: row.try_get("doc_type")?,
        title: row.try_get("title")?,
        counterparty: row.try_get("counterparty")?,
        sender_domain: row.try_get("sender_domain")?,
        amount_minor: row.try_get("amount_minor")?,
        currency: row.try_get("currency")?,
        due_at: decode_optional_timestamp(row.try_get("due_at")?)?,
        due_words: row.try_get("due_words")?,
        act_by_at: decode_optional_timestamp(row.try_get("act_by_at")?)?,
        surface_at: decode_optional_timestamp(row.try_get("surface_at")?)?,
        scheduled_for: decode_optional_timestamp(row.try_get("scheduled_for")?)?,
        action_url: row.try_get("action_url")?,
        action_domain: row.try_get("action_domain")?,
        relevant_until: decode_optional_timestamp(row.try_get("relevant_until")?)?,
        window_source: row.try_get("window_source")?,
        state: TodoState::parse(&state)
            .ok_or_else(|| sqlx::Error::Decode(format!("unknown to-do state {state}").into()))?,
        expired_at: decode_optional_timestamp(row.try_get("expired_at")?)?,
        expired_at_birth: row.try_get::<i64, _>("expired_at_birth")? != 0,
        catchup: catchup.as_deref().and_then(TodoCatchup::parse),
        looks_done_message_id: optional_id(row.try_get("looks_done_message_id")?)?,
        looks_done_reason: row.try_get("looks_done_reason")?,
        origin: row.try_get("origin")?,
        reason: row.try_get("reason")?,
        field_sources: row.try_get("field_sources")?,
        user_edited: row.try_get::<i64, _>("user_edited")? != 0,
        commitment_id: row.try_get("commitment_id")?,
        rules_version: row.try_get("rules_version")?,
        dedup_key: row.try_get("dedup_key")?,
        surfaced_at: decode_optional_timestamp(row.try_get("surfaced_at")?)?,
        created_at: decode_timestamp(row.try_get("created_at")?)?,
        updated_at: decode_timestamp(row.try_get("updated_at")?)?,
        done_at: decode_optional_timestamp(row.try_get("done_at")?)?,
        dismissed_at: decode_optional_timestamp(row.try_get("dismissed_at")?)?,
    })
}

/// An undated reminder says nothing about when the bill fell due, so the date
/// an earlier mail stated stands. The marker tells a date carried this way from
/// one this mail stated itself and has since dropped.
async fn keep_stated_due_date(
    connection: &mut sqlx::SqliteConnection,
    record: &mut TodoRecord,
) -> Result<(), sqlx::Error> {
    const CARRIED: &str = "asks_due_carried";
    let Some(prior) = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {SELECT_COLUMNS} FROM todos WHERE account_id = ? AND dedup_key = ?"
    )))
    .bind(record.account_id.as_str())
    .bind(&record.dedup_key)
    .fetch_optional(&mut *connection)
    .await?
    .as_ref()
    .map(row_to_todo)
    .transpose()?
    else {
        return Ok(());
    };
    let known: serde_json::Map<String, serde_json::Value> =
        crate::decode_json(&prior.field_sources)?;
    if prior.due_at.is_none()
        || (prior.source_message_id == record.source_message_id && !known.contains_key(CARRIED))
    {
        return Ok(());
    }
    record.due_at = prior.due_at;
    record.due_words = prior.due_words;
    record.act_by_at = prior.act_by_at;
    let mut fields: serde_json::Map<String, serde_json::Value> =
        crate::decode_json(&record.field_sources)?;
    for key in ["due_at", "act_by_at"] {
        if let Some(value) = known.get(key) {
            fields.insert(key.into(), value.clone());
        }
    }
    if let Some(value) = known.get("due_at") {
        fields.insert(CARRIED.into(), value.clone());
    }
    record.field_sources = crate::encode_json(&fields)?;
    Ok(())
}

async fn write_todo_from_assessment(
    connection: &mut sqlx::SqliteConnection,
    record: &TodoRecord,
    answer: Option<&mxr_core::asks::AskAssessment>,
    promise: Option<&crate::PromiseForTodo>,
) -> Result<TodoUpsert, sqlx::Error> {
    let prior = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {SELECT_COLUMNS} FROM todos WHERE account_id = ? AND dedup_key = ?"
    )))
    .bind(record.account_id.as_str())
    .bind(&record.dedup_key)
    .fetch_optional(&mut *connection)
    .await?
    .as_ref()
    .map(row_to_todo)
    .transpose()?;
    let invite_order = match &prior {
        Some(previous) => crate::todo_rsvp::request_order(connection, previous, record).await?,
        None => None,
    };
    if invite_order == Some(Ordering::Less) {
        return Ok(TodoUpsert::Unchanged);
    }
    let revised_invite = invite_order == Some(Ordering::Greater);
    let reopen_rsvp = revised_invite
        && record.state == TodoState::Open
        && prior
            .as_ref()
            .is_some_and(|row| row.state == TodoState::Done);
    let reopens = format!("({REOPENS}) OR {reopen_rsvp}");
    let predicate = if answer.is_some() {
        concat!(
            "WHERE EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id = a.message_id AND m.account_id = a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id WHERE a.message_id = ?41 AND a.account_id = ?42 AND a.policy_version = ?43 AND a.input_fingerprint = ?44 AND a.input_revision = i.effective_revision AND json_extract(a.assessment_json, '$.context_token') = ?45) AND NOT EXISTS (SELECT 1 FROM todos legacy WHERE legacy.account_id = ?42 AND legacy.rules_version < 2 AND legacy.origin IN ('rule', 'schema', 'model', 'ics') AND legacy.source_message_id = ?41 AND legacy.kind = ?6) AND NOT EXISTS (SELECT 1 FROM asks_legacy_links l JOIN todos old ON old.id = l.todo_id WHERE old.account_id = ?42 AND l.dedup_key = ?35 AND ",
            asks_alias_protected_sql!("old."),
            ") AND NOT EXISTS (SELECT 1 FROM contact_commitments c WHERE c.account_id=?42 AND c.id=?33 AND (c.status != 'open' OR (c.by_when_source='user' AND (?32 != 1 OR c.by_when IS NOT ?14)) OR (c.by_when_source IS NOT 'user' AND ?32 = 1)))"
        )
    } else if promise.is_some() {
        "WHERE EXISTS (SELECT 1 FROM contact_commitments c WHERE c.id = ?41 AND c.account_id = ?42 AND c.by_when IS ?43 AND c.by_when_source IS ?44 AND c.status = ?45 AND c.what = ?46 AND c.direction = 'yours' AND (c.id GLOB c.evidence_msg_id || '::????????-????-????-????-????????????' OR c.id GLOB c.evidence_msg_id || '::promise::?*' OR c.by_when_source = 'user') AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.id = c.evidence_msg_id AND (m.account_id != c.account_id OR m.direction != 'outbound')))"
    } else {
        "WHERE 1"
    };
    let newer_source = if revised_invite {
        "1"
    } else if answer.is_some() {
        "(SELECT rowid FROM messages WHERE id = excluded.source_message_id) >= COALESCE((SELECT rowid FROM messages WHERE id = todos.source_message_id), -1)"
    } else {
        "todos.source_date IS NULL OR excluded.source_date > todos.source_date OR (excluded.source_date = todos.source_date AND excluded.source_message_id IS todos.source_message_id)"
    };
    let values = (1..=40)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "INSERT INTO todos ({COLUMNS})
         SELECT {values} {predicate}
         AND (?6 != 'payment_failed' OR json_extract(?31, '$.alert_notice.evidence') IS NOT 'payment_failed' OR EXISTS (SELECT 1 FROM todos prior WHERE prior.account_id=?2 AND prior.dedup_key=?35 AND prior.state='open'))
         ON CONFLICT(account_id, dedup_key) DO UPDATE SET
            thread_id = excluded.thread_id,
            source_message_id = excluded.source_message_id,
            source_date = excluded.source_date,
            kind = excluded.kind,
            verb = excluded.verb,
            doc_type = excluded.doc_type,
            title = excluded.title,
            counterparty = excluded.counterparty,
            sender_domain = excluded.sender_domain,
            amount_minor = excluded.amount_minor,
            currency = excluded.currency,
            due_at = excluded.due_at,
            due_words = excluded.due_words,
            act_by_at = excluded.act_by_at,
            surface_at = excluded.surface_at,
            action_url = excluded.action_url,
            action_domain = excluded.action_domain,
            relevant_until = excluded.relevant_until,
            window_source = excluded.window_source,
            origin = excluded.origin,
            reason = excluded.reason,
            field_sources = excluded.field_sources,
            user_edited = excluded.user_edited,
            commitment_id = excluded.commitment_id,
            rules_version = excluded.rules_version,
            state = CASE WHEN {reopens} THEN 'open' ELSE todos.state END,
            expired_at = CASE WHEN {reopens} THEN NULL ELSE todos.expired_at END,
            expired_at_birth = CASE WHEN {reopens} THEN 0 ELSE todos.expired_at_birth END,
            done_at = CASE WHEN {reopen_rsvp} THEN NULL ELSE todos.done_at END,
            surfaced_at = CASE WHEN {reopen_rsvp} THEN NULL ELSE todos.surfaced_at END,
            catchup = CASE WHEN {reopen_rsvp} THEN excluded.catchup ELSE todos.catchup END,
            updated_at = excluded.updated_at
         WHERE {UNTOUCHED_EXISTING}
           AND (excluded.user_edited = 0 OR todos.state NOT IN ('done', 'dismissed'))
           AND ({newer_source})
           AND (todos.source_message_id IS NOT excluded.source_message_id
                OR todos.due_at IS NOT excluded.due_at
                OR todos.rules_version <> excluded.rules_version
                OR todos.field_sources <> excluded.field_sources)
         RETURNING id, state"
    );
    let query = bind_record(sqlx::query(sqlx::AssertSqlSafe(sql)), record);
    let query = if let Some(answer) = answer {
        if answer.account_id != record.account_id
            || record.source_message_id.as_ref() != Some(&answer.message_id)
        {
            return Err(sqlx::Error::Protocol(
                "to-do source does not match asks assessment".into(),
            ));
        }
        query
            .bind(answer.message_id.as_str())
            .bind(answer.account_id.as_str())
            .bind(&answer.policy_version)
            .bind(&answer.input_fingerprint)
            .bind(crate::asks_context_token().map_err(sqlx::Error::Io)?)
    } else if let Some(promise) = promise {
        if record.account_id != promise.account_id
            || record.commitment_id.as_deref() != Some(&promise.commitment_id)
        {
            return Err(sqlx::Error::Protocol(
                "to-do does not match accepted commitment".into(),
            ));
        }
        query
            .bind(&promise.commitment_id)
            .bind(promise.account_id.as_str())
            .bind(promise.recorded_by_when.map(|at| at.timestamp()))
            .bind(promise.by_when_source.map(crate::ByWhenSource::as_str))
            .bind(&promise.status)
            .bind(&promise.what)
    } else {
        query
    };
    let row = query.fetch_optional(&mut *connection).await?;
    let Some(row) = row else {
        return Ok(TodoUpsert::Unchanged);
    };
    let id: String = row.try_get("id")?;
    let state = TodoState::parse(&row.try_get::<String, _>("state")?).unwrap_or(TodoState::Open);
    Ok(match prior {
        None => TodoUpsert::Inserted { id, state },
        Some(prior) => TodoUpsert::Updated {
            id,
            reopened: matches!(prior.state, TodoState::Expired | TodoState::Done)
                && state == TodoState::Open,
        },
    })
}

impl super::Store {
    /// Insert a detected row, or give an existing row with the same dedup
    /// key the newer evidence.
    ///
    /// An existing row is rewritten only when this evidence is at least as
    /// new as what it holds and the user hasn't touched it. An expired
    /// row whose new evidence is still in its window reopens: a reminder or
    /// final notice for a bill brings it back. A row the user let go in the
    /// catch-up stays let go.
    pub async fn upsert_detected_todo(
        &self,
        record: &TodoRecord,
    ) -> Result<TodoUpsert, sqlx::Error> {
        self.upsert_todo_from_assessment(record, None, None).await
    }

    pub async fn upsert_asks_todo(
        &self,
        record: &TodoRecord,
        answer: &mxr_core::asks::AskAssessment,
    ) -> Result<TodoUpsert, sqlx::Error> {
        if record.user_edited {
            if let Some(prior) = self
                .get_todo_by_dedup(&record.account_id, &record.dedup_key)
                .await?
            {
                if prior.user_touched() {
                    return self
                        .update_accepted_todo_date(record, &prior, Some(answer))
                        .await;
                }
            }
        }
        let mut record = record.clone();
        if record.due_at.is_none() {
            if let Some((identity, _period)) = record
                .dedup_key
                .rsplit_once('|')
                .filter(|(_, period)| period.starts_with("sent:") || period.starts_with("due:"))
            {
                let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
                let keys: Vec<String> = sqlx::query_scalar(concat!(
                    "SELECT dedup_key FROM todos WHERE account_id = ?1 AND dedup_key LIKE ?2 UNION SELECT l.dedup_key FROM asks_legacy_links l JOIN todos t ON t.id=l.todo_id WHERE t.account_id=?1 AND l.dedup_key LIKE ?2 AND ",
                    asks_alias_protected_sql!("t."),
                    " LIMIT 2"
                ))
                .bind(record.account_id.as_str())
                .bind(format!("{identity}|%"))
                .fetch_all(&mut *tx)
                .await?;
                match keys.as_slice() {
                    [key] => {
                        record.dedup_key = key.clone();
                        keep_stated_due_date(&mut tx, &mut record).await?;
                    }
                    [] => {}
                    _ => return Ok(TodoUpsert::Unchanged),
                }
                let written =
                    write_todo_from_assessment(&mut tx, &record, Some(answer), None).await?;
                tx.commit().await?;
                return Ok(written);
            }
        }
        self.upsert_todo_from_assessment(&record, Some(answer), None)
            .await
    }

    /// The accepted commitment snapshot and user-edit guard share the insert CAS.
    pub async fn upsert_accepted_promise_todo(
        &self,
        record: &TodoRecord,
        promise: &crate::PromiseForTodo,
    ) -> Result<TodoUpsert, sqlx::Error> {
        if record.account_id != promise.account_id
            || record.commitment_id.as_deref() != Some(&promise.commitment_id)
        {
            return Err(sqlx::Error::Protocol(
                "to-do does not match accepted commitment".into(),
            ));
        }
        if let Some(prior) = self
            .get_todo_by_dedup(&record.account_id, &record.dedup_key)
            .await?
        {
            if prior.user_touched() {
                if promise.by_when_source != Some(crate::ByWhenSource::User)
                    || promise.status != "open"
                    || promise.by_when != record.due_at
                    || promise.what != record.reason
                {
                    return Ok(TodoUpsert::Unchanged);
                }
                return self.update_accepted_todo_date(record, &prior, None).await;
            }
        }
        self.upsert_todo_from_assessment(record, None, Some(promise))
            .await
    }

    async fn upsert_todo_from_assessment(
        &self,
        record: &TodoRecord,
        answer: Option<&mxr_core::asks::AskAssessment>,
        promise: Option<&crate::PromiseForTodo>,
    ) -> Result<TodoUpsert, sqlx::Error> {
        let mut connection = self.writer().acquire().await?;
        write_todo_from_assessment(&mut connection, record, answer, promise).await
    }

    /// Insert a row the user made. Fails on a duplicate dedup key so a
    /// second `add` of the same thing reports it instead of overwriting.
    pub async fn insert_todo(&self, record: &TodoRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO todos ({COLUMNS})
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                     ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        );
        bind_record(sqlx::query(sqlx::AssertSqlSafe(sql)), record)
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn find_open_todo_for_message(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
        thread_id: &ThreadId,
        title: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT id FROM todos
             WHERE account_id = ?1
               AND state = 'open'
               AND (
                   source_message_id = ?2
                   OR (thread_id = ?3 AND lower(trim(title)) = lower(trim(?4)))
               )
             ORDER BY created_at ASC, id ASC
             LIMIT 1",
        )
        .bind(account_id.as_str())
        .bind(message_id.as_str())
        .bind(thread_id.as_str())
        .bind(title)
        .fetch_optional(self.reader())
        .await
    }

    pub async fn insert_manual_todo_if_absent(
        &self,
        record: &TodoRecord,
    ) -> Result<Option<String>, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT id FROM todos
             WHERE account_id = ?1
               AND state = 'open'
               AND (
                   (?2 IS NOT NULL AND source_message_id = ?2)
                   OR (?3 IS NOT NULL AND thread_id = ?3 AND lower(trim(title)) = lower(trim(?4)))
               )
             ORDER BY created_at ASC, id ASC
             LIMIT 1",
        )
        .bind(record.account_id.as_str())
        .bind(record.source_message_id.as_ref().map(MessageId::as_str))
        .bind(record.thread_id.as_ref().map(ThreadId::as_str))
        .bind(&record.title)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(existing_id) = existing {
            tx.rollback().await?;
            return Ok(Some(existing_id));
        }
        let sql = format!(
            "INSERT INTO todos ({COLUMNS})
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                     ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        );
        bind_record(sqlx::query(sqlx::AssertSqlSafe(sql)), record)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(None)
    }

    pub async fn get_todo(&self, id: &str) -> Result<Option<TodoRecord>, sqlx::Error> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM todos WHERE id = ?");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(self.reader())
            .await?
            .as_ref()
            .map(row_to_todo)
            .transpose()
    }

    pub async fn get_todo_by_dedup(
        &self,
        account_id: &AccountId,
        dedup_key: &str,
    ) -> Result<Option<TodoRecord>, sqlx::Error> {
        let sql =
            format!("SELECT {SELECT_COLUMNS} FROM todos WHERE account_id = ? AND dedup_key = ?");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_id.as_str())
            .bind(dedup_key)
            .fetch_optional(self.reader())
            .await?
            .as_ref()
            .map(row_to_todo)
            .transpose()
    }

    /// Rows by id, in no particular order; unknown ids are skipped.
    pub async fn get_todos(&self, ids: &[String]) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM todos WHERE id IN ({})",
                in_list(chunk.len())
            );
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id);
            }
            for row in query.fetch_all(self.reader()).await? {
                out.push(row_to_todo(&row)?);
            }
        }
        Ok(out)
    }

    /// Undo of a mode's done: rows it ticked off go back to open with the
    /// `user_edited` they had, so an undo never makes a row the user's.
    /// Only rows still done are touched. Returns how many reopened.
    pub async fn reopen_ticked_todos(
        &self,
        priors: &[crate::TodoTickPrior],
        now: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        Ok(self.reopen_ticked_todo_ids(priors, None, now).await?.len() as u64)
    }

    pub async fn reopen_ticked_todo_ids(
        &self,
        priors: &[crate::TodoTickPrior],
        ticked_at: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let mut reopened = Vec::new();
        for prior in priors {
            let changed = sqlx::query(
                "UPDATE todos SET state = 'open', done_at = NULL, user_edited = ?2,
                     updated_at = ?3
                 WHERE id = ?1 AND state = 'done'
                   AND (?4 IS NULL OR (done_at = ?4 AND updated_at = ?4))",
            )
            .bind(&prior.id)
            .bind(prior.user_edited)
            .bind(now.timestamp())
            .bind(ticked_at)
            .execute(self.writer())
            .await?;
            if changed.rows_affected() != 0 {
                reopened.push(prior.id.clone());
            }
        }
        Ok(reopened)
    }

    /// Open rows on these threads: what holds a thread in Todos.
    pub async fn open_todos_for_threads(
        &self,
        account_id: &AccountId,
        thread_ids: &[ThreadId],
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        if thread_ids.is_empty() {
            return Ok(Vec::new());
        }
        let wanted =
            serde_json::to_string(&thread_ids.iter().map(ThreadId::as_str).collect::<Vec<_>>())
                .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM todos
             WHERE account_id = ?1 AND state = 'open'
               AND thread_id IN (SELECT value FROM json_each(?2))"
        );
        let records = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_id.as_str())
            .bind(wanted)
            .fetch_all(self.reader())
            .await?
            .iter()
            .map(row_to_todo)
            .collect::<Result<Vec<_>, _>>()?;
        self.fresh_asks_todos(records).await
    }

    /// Ids that start with `prefix`, at most `limit`, so a client can take
    /// the short form it printed.
    pub async fn find_todo_ids_by_prefix(
        &self,
        prefix: &str,
        limit: u32,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar::<_, String>(
            "SELECT id FROM todos WHERE substr(id, 1, length(?1)) = ?1 ORDER BY id LIMIT ?2",
        )
        .bind(prefix)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await
    }

    /// What the runway reads: every open row, and rows done since `done_since`.
    pub async fn list_runway_todos(
        &self,
        account_id: Option<&AccountId>,
        done_since: DateTime<Utc>,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM todos
             WHERE (?1 IS NULL OR account_id = ?1)
               AND (state = 'open' OR (state = 'done' AND done_at >= ?2))"
        );
        let records = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_id.map(AccountId::as_str))
            .bind(done_since.timestamp())
            .fetch_all(self.reader())
            .await?
            .iter()
            .map(row_to_todo)
            .collect::<Result<Vec<_>, _>>()?;
        self.fresh_asks_todos(records).await
    }

    /// Rows in one state, newest change first.
    pub async fn list_todos_in_state(
        &self,
        account_id: Option<&AccountId>,
        state: TodoState,
        limit: u32,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM todos
             WHERE (?1 IS NULL OR account_id = ?1) AND state = ?2
             ORDER BY COALESCE(expired_at, done_at, dismissed_at, updated_at) DESC, id
             LIMIT ?3"
        );
        let records = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_id.map(AccountId::as_str))
            .bind(state.as_str())
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?
            .iter()
            .map(row_to_todo)
            .collect::<Result<Vec<_>, _>>()?;
        self.fresh_asks_todos(records).await
    }

    pub async fn count_todos_in_state(
        &self,
        account_id: Option<&AccountId>,
        state: TodoState,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM todos WHERE (?1 IS NULL OR account_id = ?1) AND state = ?2",
        )
        .bind(account_id.map(AccountId::as_str))
        .bind(state.as_str())
        .fetch_one(self.reader())
        .await
    }

    /// The catch-up batch: pending rows, by act-by then newest evidence.
    pub async fn list_catchup_todos(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM todos
             WHERE (?1 IS NULL OR account_id = ?1) AND state = 'open' AND catchup = 'pending'
             ORDER BY act_by_at IS NULL, act_by_at, source_date DESC, id"
        );
        let records = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account_id.map(AccountId::as_str))
            .fetch_all(self.reader())
            .await?
            .iter()
            .map(row_to_todo)
            .collect::<Result<Vec<_>, _>>()?;
        self.fresh_asks_todos(records).await
    }

    pub async fn count_catchup_todos(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<i64, sqlx::Error> {
        Ok(i64::try_from(self.list_catchup_todos(account_id).await?.len()).unwrap_or(i64::MAX))
    }

    pub async fn count_catchup_overflow(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM todos
             WHERE (?1 IS NULL OR account_id = ?1) AND catchup = 'overflow' AND state = 'expired'",
        )
        .bind(account_id.map(AccountId::as_str))
        .fetch_one(self.reader())
        .await
    }

    /// Keeps the catch-up batch at `max` rows across every account, since
    /// the batch is shown as one list: by act-by, then the newest evidence.
    /// The rest expire as overflow. Returns how many went.
    pub async fn trim_todo_catchup(
        &self,
        max: u32,
        now: DateTime<Utc>,
    ) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE todos
             SET state = 'expired', catchup = 'overflow', expired_at = ?2,
                 expired_at_birth = 1, updated_at = ?2
             WHERE id IN (
                 SELECT id FROM todos
                 WHERE state = 'open' AND catchup = 'pending'
                 ORDER BY act_by_at IS NULL, act_by_at, source_date DESC, id
                 LIMIT -1 OFFSET ?1)",
        )
        .bind(i64::from(max))
        .bind(now.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    /// Rows expired by the sweep (not at birth) since `since`.
    pub async fn count_todos_expired_since(
        &self,
        account_id: Option<&AccountId>,
        since: DateTime<Utc>,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM todos
             WHERE (?1 IS NULL OR account_id = ?1) AND state = 'expired'
               AND expired_at_birth = 0 AND expired_at > ?2
               AND COALESCE(catchup, '') NOT IN ('let_go', 'overflow')",
        )
        .bind(account_id.map(AccountId::as_str))
        .bind(since.timestamp())
        .fetch_one(self.reader())
        .await
    }

    /// Moves rows to `state`, only from the states in `from`. Returns the
    /// ids that changed. `done` and `dismissed` stamp their time; `open`
    /// clears every end and marks the row as the user's, so it never
    /// expires again; `expired` is a user's let go and stamps `expired_at`.
    pub async fn set_todos_state(
        &self,
        ids: &[String],
        from: &[TodoState],
        to: TodoState,
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let set = match to {
            TodoState::Done => "state = 'done', done_at = ?1",
            TodoState::Dismissed => "state = 'dismissed', dismissed_at = ?1",
            TodoState::Expired => "state = 'expired', expired_at = ?1, expired_at_birth = 0",
            TodoState::Open => {
                "state = 'open', done_at = NULL, dismissed_at = NULL, expired_at = NULL,
                 expired_at_birth = 0, user_edited = 1,
                 catchup = CASE WHEN catchup IN ('let_go', 'overflow') THEN 'kept' ELSE catchup END"
            }
        };
        let from_list = from
            .iter()
            .map(|state| format!("'{}'", state.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut changed = Vec::new();
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "UPDATE todos SET {set}, updated_at = ?1
                 WHERE id IN ({}) AND state IN ({from_list})
                 RETURNING id",
                in_list_after_first(chunk.len())
            );
            let mut query =
                sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql)).bind(now.timestamp());
            for id in chunk {
                query = query.bind(id);
            }
            changed.extend(query.fetch_all(self.writer()).await?);
        }
        Ok(changed)
    }

    /// Keeps catch-up rows: out of the batch, into the runway, and the
    /// user's from now on.
    pub async fn keep_catchup_todos(
        &self,
        ids: &[String],
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let mut changed = Vec::new();
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "UPDATE todos SET catchup = 'kept', user_edited = 1, updated_at = ?1
                 WHERE id IN ({}) AND state = 'open' AND catchup = 'pending'
                 RETURNING id",
                in_list_after_first(chunk.len())
            );
            let mut query =
                sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql)).bind(now.timestamp());
            for id in chunk {
                query = query.bind(id);
            }
            changed.extend(query.fetch_all(self.writer()).await?);
        }
        Ok(changed)
    }

    /// Lets go of catch-up rows: expired, and marked as the user's choice so
    /// newer evidence doesn't bring them back and they never count as
    /// "expired since you last looked".
    pub async fn let_go_catchup_todos(
        &self,
        ids: &[String],
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let mut changed = Vec::new();
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "UPDATE todos SET state = 'expired', catchup = 'let_go', expired_at = ?1,
                        expired_at_birth = 0, updated_at = ?1
                 WHERE id IN ({}) AND state = 'open' AND catchup = 'pending'
                 RETURNING id",
                in_list_after_first(chunk.len())
            );
            let mut query =
                sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql)).bind(now.timestamp());
            for id in chunk {
                query = query.bind(id);
            }
            changed.extend(query.fetch_all(self.writer()).await?);
        }
        Ok(changed)
    }

    /// Puts catch-up rows you kept or let go back in the batch, undecided:
    /// the undo of either choice.
    pub async fn undecide_catchup_todos(
        &self,
        ids: &[String],
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let mut changed = Vec::new();
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "UPDATE todos SET state = 'open', catchup = 'pending', expired_at = NULL,
                        updated_at = ?1
                 WHERE id IN ({})
                   AND ((state = 'open' AND catchup = 'kept')
                        OR (state = 'expired' AND catchup = 'let_go'))
                 RETURNING id",
                in_list_after_first(chunk.len())
            );
            let mut query =
                sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql)).bind(now.timestamp());
            for id in chunk {
                query = query.bind(id);
            }
            changed.extend(query.fetch_all(self.writer()).await?);
        }
        Ok(changed)
    }

    /// What the first run found already over, by kind (the catch-up's
    /// overflow is counted separately).
    pub async fn count_todos_expired_at_birth_by_kind(
        &self,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<(String, i64)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT kind, COUNT(*) AS n FROM todos
             WHERE (?1 IS NULL OR account_id = ?1) AND state = 'expired'
               AND expired_at_birth = 1 AND COALESCE(catchup, '') <> 'overflow'
             GROUP BY kind ORDER BY n DESC, kind",
        )
        .bind(account_id.map(AccountId::as_str))
        .fetch_all(self.reader())
        .await?;
        rows.iter()
            .map(|row| Ok((row.try_get("kind")?, row.try_get("n")?)))
            .collect()
    }

    /// Writes the user's edit of a row: every user-editable field, the
    /// provenance, and the mark that it is the user's now.
    pub async fn update_todo_by_user(
        &self,
        record: &TodoRecord,
        now: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE todos SET
                kind = ?2, verb = ?3, title = ?4, counterparty = ?5, amount_minor = ?6,
                currency = ?7, due_at = ?8, due_words = ?9, act_by_at = ?10, surface_at = ?11,
                relevant_until = ?12, window_source = ?13, field_sources = ?14,
                scheduled_for = ?15, user_edited = 1, updated_at = ?16,
                surfaced_at = CASE WHEN surface_at IS ?11 THEN surfaced_at ELSE NULL END
             WHERE id = ?1",
        )
        .bind(&record.id)
        .bind(&record.kind)
        .bind(&record.verb)
        .bind(&record.title)
        .bind(&record.counterparty)
        .bind(record.amount_minor)
        .bind(&record.currency)
        .bind(ts(record.due_at))
        .bind(&record.due_words)
        .bind(ts(record.act_by_at))
        .bind(ts(record.surface_at))
        .bind(ts(record.relevant_until))
        .bind(&record.window_source)
        .bind(&record.field_sources)
        .bind(ts(record.scheduled_for))
        .bind(now.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_open_todos_for_resolution_context(
        &self,
        account_id: &AccountId,
        sender_email: &str,
        thread_id: &ThreadId,
        outbound: bool,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let rows = if outbound {
            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM todos
                 WHERE account_id = ?1 AND state = 'open' AND thread_id = ?2"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(account_id.as_str())
                .bind(thread_id.as_str())
                .fetch_all(self.reader())
                .await?
        } else {
            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM todos
                 WHERE account_id = ?1 AND state = 'open'
                   AND (thread_id = ?2 OR EXISTS (
                     SELECT 1 FROM messages source
                     WHERE source.id = todos.source_message_id
                       AND source.account_id = todos.account_id
                       AND LOWER(source.from_email) = LOWER(?3)
                   ))"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(account_id.as_str())
                .bind(thread_id.as_str())
                .bind(sender_email.trim())
                .fetch_all(self.reader())
                .await?
        };
        rows.iter().map(row_to_todo).collect()
    }

    pub async fn list_todo_resolution_candidate_messages(
        &self,
        todo_id: &str,
        limit: u32,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        let rows = sqlx::query(
            "WITH candidates AS (
                 SELECT later.id, later.date FROM todos t
                 JOIN messages source ON source.id = t.source_message_id
                   AND source.account_id = t.account_id
                 JOIN messages later ON later.account_id = t.account_id
                   AND (later.date > source.date OR (later.date = source.date AND later.id > source.id))
                   AND (
                       (later.direction = 'inbound'
                        AND (LOWER(later.from_email) = LOWER(source.from_email)
                             OR later.thread_id = source.thread_id))
                       OR (later.direction = 'outbound'
                           AND later.thread_id = source.thread_id)
                   )
                 WHERE t.id = ?1 AND t.state = 'open'
             ), newest AS (
                 SELECT id, date FROM candidates
                 ORDER BY date DESC, id DESC LIMIT ?2
             )
             SELECT id FROM newest ORDER BY date ASC, id ASC",
        )
        .bind(todo_id)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        rows.iter()
            .map(|row| decode_id(&row.try_get::<String, _>("id")?))
            .collect()
    }

    /// The sweep: expires open detected rows past their window. Bills and
    /// promises stay "was due" until the user acts, and rows the user made
    /// or touched never expire.
    pub async fn expire_lapsed_todos(&self, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
        let sql = format!(
            "UPDATE todos SET state = 'expired', expired_at = ?1, updated_at = ?1
             WHERE {EXPIRABLE} AND relevant_until IS NOT NULL AND relevant_until < ?1"
        );
        let result = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(now.timestamp())
            .execute(self.writer())
            .await?;
        Ok(result.rows_affected())
    }

    /// Claims rows whose surface time has come: sets `surfaced_at` in the
    /// statement that finds them, so each is announced once, even across
    /// restarts. The user's own date wins over the computed one.
    pub async fn claim_surfaced_todos(
        &self,
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar::<_, String>(
            "UPDATE todos SET surfaced_at = ?1
             WHERE state = 'open' AND surfaced_at IS NULL
               AND COALESCE(catchup, '') <> 'pending'
               AND COALESCE(scheduled_for, surface_at) <= ?1
             RETURNING id",
        )
        .bind(now.timestamp())
        .fetch_all(self.writer())
        .await
    }

    pub async fn retitle_detected_todo(
        &self,
        before: &TodoRecord,
        title: &str,
        seen: (&str, &str),
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let sql = format!(
            "UPDATE todos SET title = ?2
             WHERE id = ?1 AND title = ?3 AND field_sources = ?4 AND state = 'open'
               AND scheduled_for IS NULL AND {UNTOUCHED_EXISTING}
               AND NOT EXISTS (SELECT 1 FROM todo_microsoft_exports e WHERE e.todo_id = todos.id)
               AND NOT EXISTS (SELECT 1 FROM todo_resolution_suggestions s
                                WHERE s.todo_id = todos.id AND s.status = 'accepted')"
        );
        let changed = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&before.id)
            .bind(title)
            .bind(&before.title)
            .bind(&before.field_sources)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        if !changed {
            tx.rollback().await?;
            return Ok(false);
        }
        let after = TodoRecord {
            title: title.to_string(),
            ..before.clone()
        };
        sqlx::query(
            "UPDATE todo_resolution_suggestions SET task_fingerprint = ?3
             WHERE todo_id = ?1 AND status = 'pending' AND task_fingerprint = ?2",
        )
        .bind(&before.id)
        .bind(crate::todo_resolution_fingerprint(before))
        .bind(crate::todo_resolution_fingerprint(&after))
        .execute(&mut *tx)
        .await?;
        let (old_revision, new_revision) = seen;
        sqlx::query(
            "INSERT INTO mode_row_seen (account_id, mode, row_id, revision, seen_at)
             SELECT account_id, mode, row_id, ?4, seen_at FROM mode_row_seen
              WHERE account_id = ?1 AND mode = 'todo' AND row_id = ?2 AND revision = ?3
             ON CONFLICT DO NOTHING",
        )
        .bind(before.account_id.as_str())
        .bind(&before.id)
        .bind(old_revision)
        .bind(new_revision)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn schedule_todo(
        &self,
        id: &str,
        at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE todos SET scheduled_for = ?2, surfaced_at = NULL, updated_at = ?3
             WHERE id = ?1 AND state = 'open'",
        )
        .bind(id)
        .bind(ts(at))
        .bind(now.timestamp())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected() > 0)
    }
}

pub(crate) fn bind_record<'q>(
    query: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    record: &'q TodoRecord,
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    query
        .bind(&record.id)
        .bind(record.account_id.as_str())
        .bind(record.thread_id.as_ref().map(ThreadId::as_str))
        .bind(record.source_message_id.as_ref().map(MessageId::as_str))
        .bind(ts(record.source_date))
        .bind(&record.kind)
        .bind(&record.verb)
        .bind(&record.doc_type)
        .bind(&record.title)
        .bind(&record.counterparty)
        .bind(&record.sender_domain)
        .bind(record.amount_minor)
        .bind(&record.currency)
        .bind(ts(record.due_at))
        .bind(&record.due_words)
        .bind(ts(record.act_by_at))
        .bind(ts(record.surface_at))
        .bind(ts(record.scheduled_for))
        .bind(&record.action_url)
        .bind(&record.action_domain)
        .bind(ts(record.relevant_until))
        .bind(&record.window_source)
        .bind(record.state.as_str())
        .bind(ts(record.expired_at))
        .bind(i64::from(record.expired_at_birth))
        .bind(record.catchup.map(TodoCatchup::as_str))
        .bind(record.looks_done_message_id.as_ref().map(MessageId::as_str))
        .bind(&record.looks_done_reason)
        .bind(&record.origin)
        .bind(&record.reason)
        .bind(&record.field_sources)
        .bind(i64::from(record.user_edited))
        .bind(&record.commitment_id)
        .bind(record.rules_version)
        .bind(&record.dedup_key)
        .bind(ts(record.surfaced_at))
        .bind(record.created_at.timestamp())
        .bind(record.updated_at.timestamp())
        .bind(ts(record.done_at))
        .bind(ts(record.dismissed_at))
}

#[cfg(test)]
mod tests;
