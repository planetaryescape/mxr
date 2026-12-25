use crate::mail_change::{recount_on, write_message, MessageChange};
use crate::mode_done::{put_back_marks_on, ModeDonePrior};
use crate::{decode_id, decode_json, encode_json};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, LabelId, MessageId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPush {
    pub message_id: MessageId,
    pub account_id: AccountId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    /// An undo of a change the mail server may or may not have made: the
    /// labels to end up with, worked out against the server when it is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<Vec<String>>,
}

/// What the waiting changes to a message replaced here, so it can be put back
/// when the mail server will not take them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Before {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starred: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<LabelId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<LabelId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<ModeDonePrior>,
}

/// A change that still waited for the mail server when a later one was laid
/// over it. Undo of the later one brings this one back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierPush {
    pub push: ProviderPush,
    #[serde(default)]
    before: Before,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    push: ProviderPush,
    #[serde(default)]
    before: Before,
    #[serde(default)]
    tried: bool,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    strikes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
}

impl Stored {
    fn fresh(push: ProviderPush, before: Before, tried: bool) -> Self {
        Self {
            push,
            before,
            tried,
            attempts: 0,
            strikes: 0,
            failed_at: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedPush {
    pub push: ProviderPush,
    pub attempts: u32,
    /// The mail server may have made this change, whatever it answered.
    pub tried: bool,
    stored: Stored,
    raw: String,
}

/// How one queued change left the queue.
#[derive(Debug, Clone)]
pub enum PushEnd {
    /// The server has it. Write it here again, in case a sync took it back.
    Sent(Box<MessageChange>),
    /// There is no message to change any more.
    Gone,
    /// The server will not take it: put back what it replaced here, except
    /// the read state when the server did take that part.
    Refused { read_sent: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckPushes {
    pub count: u32,
    pub oldest: DateTime<Utc>,
    pub last_error: String,
}

impl ProviderPush {
    fn over(&self, older: Self) -> Self {
        let mut merged = self.clone();
        merged.read = merged.read.or(older.read);
        if self.back_to.is_some() {
            return merged;
        }
        if self.add.is_empty() && self.remove.is_empty() {
            merged.back_to = older.back_to;
        }
        for label in older.add {
            if !self.add.contains(&label) && !self.remove.contains(&label) {
                merged.add.push(label);
            }
        }
        for label in older.remove {
            if !self.add.contains(&label) && !self.remove.contains(&label) {
                merged.remove.push(label);
            }
        }
        merged
    }
}

impl Before {
    fn then(mut self, later: Self) -> Self {
        self.read = self.read.or(later.read);
        self.starred = self.starred.or(later.starred);
        for id in later.add {
            if !self.add.contains(&id) && !self.remove.contains(&id) {
                self.add.push(id);
            }
        }
        for id in later.remove {
            if !self.add.contains(&id) && !self.remove.contains(&id) {
                self.remove.push(id);
            }
        }
        for mark in later.marks {
            if !self.marks.iter().any(|kept| kept.mode == mark.mode) {
                self.marks.push(mark);
            }
        }
        self
    }
}

impl QueuedPush {
    fn decode(raw: String) -> Result<Self, sqlx::Error> {
        let stored: Stored = decode_json(&raw)?;
        Ok(Self {
            push: stored.push.clone(),
            attempts: stored.attempts,
            tried: stored.tried,
            stored,
            raw,
        })
    }

    /// How often the server has failed this change while a sync of the same
    /// account worked in between, counting a failure now.
    pub fn strikes(&self, last_synced: Option<DateTime<Utc>>) -> u32 {
        let server_works = self
            .stored
            .failed_at
            .zip(last_synced)
            .is_some_and(|(failed, synced)| synced > failed);
        self.stored.strikes + u32::from(server_works)
    }

    fn take_back(&self, read_sent: bool) -> MessageChange {
        let before = &self.stored.before;
        MessageChange {
            message_id: self.push.message_id.clone(),
            account_id: self.push.account_id.clone(),
            read: before.read.filter(|_| !read_sent),
            starred: before.starred,
            add: before.add.clone(),
            remove: before.remove.clone(),
            log: None,
            push: None,
        }
    }
}

fn key(message_id: &MessageId) -> String {
    format!("push:{message_id}")
}

pub(crate) async fn cancel_push_on(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM mutation_jobs WHERE job_id = ? AND kind = 'provider_push'")
        .bind(key(message_id))
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn queue_push_on(
    conn: &mut sqlx::SqliteConnection,
    push: &ProviderPush,
    before: Before,
    now: DateTime<Utc>,
) -> Result<Option<EarlierPush>, sqlx::Error> {
    let Some(older) = waiting_on(conn, &push.message_id).await? else {
        write_push_on(conn, &Stored::fresh(push.clone(), before, false), now).await?;
        return Ok(None);
    };
    let earlier = EarlierPush {
        push: older.push.clone(),
        before: older.before.clone(),
    };
    let merged = Stored::fresh(
        push.over(older.push),
        older.before.then(before),
        older.tried,
    );
    write_push_on(conn, &merged, now).await?;
    Ok(Some(earlier))
}

/// Takes the later change off a message and leaves the earlier one waiting.
///
/// A waiting undo is left as it is: it was asked for after the change taken
/// off here. With nothing waiting, the server has answered both changes, so
/// only an earlier undo still has something to ask of it.
pub(crate) async fn bring_back_push_on(
    conn: &mut sqlx::SqliteConnection,
    earlier: &EarlierPush,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let tried = match waiting_on(conn, &earlier.push.message_id).await? {
        Some(waiting) if waiting.push.back_to.is_some() => return Ok(false),
        Some(waiting) => waiting.tried,
        None if earlier.push.back_to.is_none() => return Ok(false),
        None => true,
    };
    let stored = Stored::fresh(earlier.push.clone(), earlier.before.clone(), tried);
    write_push_on(conn, &stored, now).await?;
    let read_as_asked = MessageChange {
        message_id: earlier.push.message_id.clone(),
        account_id: earlier.push.account_id.clone(),
        read: earlier.push.read,
        starred: None,
        add: Vec::new(),
        remove: Vec::new(),
        log: None,
        push: None,
    };
    Ok(write_message(conn, &read_as_asked, now).await?.changed)
}

async fn waiting_on(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
) -> Result<Option<Stored>, sqlx::Error> {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT data_json FROM mutation_jobs WHERE job_id = ? AND kind = 'provider_push'",
    )
    .bind(key(message_id))
    .fetch_optional(conn)
    .await?;
    raw.as_deref().map(decode_json).transpose()
}

async fn write_push_on(
    conn: &mut sqlx::SqliteConnection,
    stored: &Stored,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mutation_jobs (job_id, kind, status, started_at, data_json)
         VALUES (?1, 'provider_push', 'queued', ?2, ?3)
         ON CONFLICT(job_id) DO UPDATE SET
             started_at = excluded.started_at, data_json = excluded.data_json",
    )
    .bind(key(&stored.push.message_id))
    .bind(now.timestamp_millis())
    .bind(encode_json(stored)?)
    .execute(conn)
    .await?;
    Ok(())
}

async fn replace_push_on(
    conn: &mut sqlx::SqliteConnection,
    queued: &QueuedPush,
    next: &Stored,
) -> Result<Option<String>, sqlx::Error> {
    let next = encode_json(next)?;
    let replaced =
        sqlx::query("UPDATE mutation_jobs SET data_json = ? WHERE job_id = ? AND data_json = ?")
            .bind(&next)
            .bind(key(&queued.push.message_id))
            .bind(&queued.raw)
            .execute(conn)
            .await?
            .rows_affected()
            == 1;
    Ok(replaced.then_some(next))
}

async fn end_push_on(
    conn: &mut sqlx::SqliteConnection,
    queued: &QueuedPush,
    end: &PushEnd,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let ended = sqlx::query("DELETE FROM mutation_jobs WHERE job_id = ? AND data_json = ?")
        .bind(key(&queued.push.message_id))
        .bind(&queued.raw)
        .execute(&mut *conn)
        .await?
        .rows_affected()
        == 1;
    if !ended {
        return Ok(false);
    }
    match end {
        PushEnd::Sent(wanted) => Ok(write_message(conn, wanted, now).await?.changed),
        PushEnd::Gone => Ok(false),
        PushEnd::Refused { read_sent } => {
            put_back_marks_on(conn, &queued.stored.before.marks).await?;
            let taken_back = queued.take_back(*read_sent);
            Ok(write_message(conn, &taken_back, now).await?.changed)
        }
    }
}

pub(crate) async fn take_back_unsent_on(
    conn: &mut sqlx::SqliteConnection,
) -> Result<(), sqlx::Error> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT data_json FROM mutation_jobs WHERE kind = 'provider_push'")
            .fetch_all(&mut *conn)
            .await?;
    let now = Utc::now();
    let mut accounts = BTreeSet::new();
    for raw in rows {
        let queued = QueuedPush::decode(raw)?;
        end_push_on(conn, &queued, &PushEnd::Refused { read_sent: false }, now).await?;
        accounts.insert(queued.push.account_id.as_str());
    }
    recount_on(conn, accounts).await
}

impl super::Store {
    pub async fn accounts_with_queued_pushes(&self) -> Result<Vec<AccountId>, sqlx::Error> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT json_extract(data_json, '$.account_id')
             FROM mutation_jobs WHERE kind = 'provider_push'",
        )
        .fetch_all(self.reader())
        .await?;
        ids.iter().map(|id| decode_id(id)).collect()
    }

    pub async fn queued_pushes(
        &self,
        account_id: &AccountId,
        limit: u32,
    ) -> Result<Vec<QueuedPush>, sqlx::Error> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT data_json FROM mutation_jobs
             WHERE kind = 'provider_push' AND json_extract(data_json, '$.account_id') = ?
             ORDER BY json_extract(data_json, '$.attempts'), started_at, job_id
             LIMIT ?",
        )
        .bind(account_id.as_str())
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(QueuedPush::decode).collect()
    }

    /// The changes the mail server has failed at least once and not taken yet.
    pub async fn stuck_pushes(&self) -> Result<Option<StuckPushes>, sqlx::Error> {
        let (count, oldest, last_error): (u32, Option<i64>, Option<String>) = sqlx::query_as(
            "SELECT COUNT(*), MIN(started_at), MAX(json_extract(data_json, '$.last_error'))
             FROM mutation_jobs
             WHERE kind = 'provider_push' AND json_extract(data_json, '$.attempts') > 0",
        )
        .fetch_one(self.reader())
        .await?;
        Ok(oldest
            .and_then(DateTime::from_timestamp_millis)
            .map(|oldest| StuckPushes {
                count,
                oldest,
                last_error: last_error.unwrap_or_default(),
            }))
    }

    pub async fn queued_push(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<QueuedPush>, sqlx::Error> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT data_json FROM mutation_jobs WHERE job_id = ? AND kind = 'provider_push'",
        )
        .bind(key(message_id))
        .fetch_optional(self.reader())
        .await?;
        raw.map(QueuedPush::decode).transpose()
    }

    /// Records that these changes are about to go out, so that no later undo
    /// takes them for unsent. A change that was replaced since is left out.
    pub async fn start_pushes(&self, rows: &[QueuedPush]) -> Result<Vec<QueuedPush>, sqlx::Error> {
        let mut started = Vec::with_capacity(rows.len());
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        for queued in rows {
            if queued.tried {
                started.push(queued.clone());
                continue;
            }
            let next = Stored {
                tried: true,
                ..queued.stored.clone()
            };
            if let Some(raw) = replace_push_on(&mut tx, queued, &next).await? {
                started.push(QueuedPush::decode(raw)?);
            }
        }
        tx.commit().await?;
        Ok(started)
    }

    /// Takes these changes out of the queue. Returns whether any of their
    /// messages looks different here now.
    pub async fn finish_pushes(
        &self,
        ended: &[(QueuedPush, PushEnd)],
    ) -> Result<bool, sqlx::Error> {
        if ended.is_empty() {
            return Ok(false);
        }
        let now = Utc::now();
        let mut changed = BTreeSet::new();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        for (queued, end) in ended {
            if end_push_on(&mut tx, queued, end, now).await? {
                changed.insert(queued.push.account_id.as_str());
            }
        }
        let any = !changed.is_empty();
        recount_on(&mut tx, changed).await?;
        tx.commit().await?;
        Ok(any)
    }

    pub async fn fail_push(
        &self,
        queued: &QueuedPush,
        error: &str,
        strikes: u32,
    ) -> Result<(), sqlx::Error> {
        let next = Stored {
            tried: true,
            attempts: queued.attempts.saturating_add(1),
            strikes,
            failed_at: Some(Utc::now()),
            last_error: Some(error.to_string()),
            ..queued.stored.clone()
        };
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        replace_push_on(&mut tx, queued, &next).await?;
        tx.commit().await
    }

    pub async fn drop_queued_pushes(&self, account_id: &AccountId) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "DELETE FROM mutation_jobs
             WHERE kind = 'provider_push' AND json_extract(data_json, '$.account_id') = ?",
        )
        .bind(account_id.as_str())
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MailChange, Store};

    fn push(message_id: &MessageId, account_id: &AccountId) -> ProviderPush {
        ProviderPush {
            message_id: message_id.clone(),
            account_id: account_id.clone(),
            read: Some(true),
            add: Vec::new(),
            remove: vec!["INBOX".into()],
            back_to: None,
        }
    }

    async fn queue(store: &Store, push: ProviderPush) {
        store
            .apply_mail_change(&MailChange {
                messages: vec![MessageChange {
                    message_id: push.message_id.clone(),
                    account_id: push.account_id.clone(),
                    read: None,
                    starred: None,
                    add: Vec::new(),
                    remove: Vec::new(),
                    log: None,
                    push: Some(push),
                }],
                ..Default::default()
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_later_change_replaces_the_waiting_one_and_survives_its_completion() {
        let store = Store::in_memory().await.unwrap();
        let (message, account) = (MessageId::new(), AccountId::new());
        let mut first = push(&message, &account);
        first.remove.push("Work".into());
        queue(&store, first).await;
        let in_flight = store.queued_push(&message).await.unwrap().unwrap();

        queue(
            &store,
            ProviderPush {
                read: Some(false),
                add: vec!["INBOX".into()],
                remove: Vec::new(),
                ..push(&message, &account)
            },
        )
        .await;
        store
            .finish_pushes(&[(in_flight, PushEnd::Gone)])
            .await
            .unwrap();

        let waiting = store.queued_pushes(&account, 10).await.unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].push.read, Some(false));
        assert_eq!(waiting[0].push.add, ["INBOX"]);
        assert_eq!(
            waiting[0].push.remove,
            ["Work"],
            "the part the later change says nothing about still goes out"
        );
    }

    #[tokio::test]
    async fn a_failed_push_waits_behind_fresh_ones_and_stays_out_of_the_job_list() {
        let store = Store::in_memory().await.unwrap();
        let account = AccountId::new();
        let (stuck, fresh) = (MessageId::new(), MessageId::new());
        queue(&store, push(&stuck, &account)).await;
        let queued = store.queued_push(&stuck).await.unwrap().unwrap();
        store.fail_push(&queued, "offline", 0).await.unwrap();
        queue(&store, push(&fresh, &account)).await;

        let order: Vec<MessageId> = store
            .queued_pushes(&account, 10)
            .await
            .unwrap()
            .into_iter()
            .map(|queued| queued.push.message_id)
            .collect();
        assert_eq!(order, [fresh, stuck.clone()]);
        assert_eq!(
            store.queued_push(&stuck).await.unwrap().unwrap().attempts,
            1
        );
        let waiting = store.stuck_pushes().await.unwrap().unwrap();
        assert_eq!((waiting.count, waiting.last_error.as_str()), (1, "offline"));
        assert_eq!(
            store.accounts_with_queued_pushes().await.unwrap(),
            std::slice::from_ref(&account)
        );

        store.prune_mutation_jobs(0).await.unwrap();
        assert!(store.list_mutation_jobs(10).await.unwrap().is_empty());
        assert!(store
            .list_unfinished_mutation_jobs()
            .await
            .unwrap()
            .is_empty());
        assert_eq!(store.queued_pushes(&account, 10).await.unwrap().len(), 2);
        assert_eq!(store.drop_queued_pushes(&account).await.unwrap(), 2);
    }
}
