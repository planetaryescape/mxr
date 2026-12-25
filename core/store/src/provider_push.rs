use crate::mail_change::{write_message, MessageChange};
use crate::{decode_id, decode_json, encode_json};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPush {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub provider_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    push: ProviderPush,
    #[serde(default)]
    attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedPush {
    pub push: ProviderPush,
    pub attempts: u32,
    raw: String,
}

impl ProviderPush {
    fn over(&self, older: Self) -> Self {
        let mut merged = self.clone();
        merged.read = merged.read.or(older.read);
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

impl QueuedPush {
    fn decode(raw: String) -> Result<Self, sqlx::Error> {
        let stored: Stored = decode_json(&raw)?;
        Ok(Self {
            push: stored.push,
            attempts: stored.attempts,
            raw,
        })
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
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let key = key(&push.message_id);
    let waiting: Option<String> = sqlx::query_scalar(
        "SELECT data_json FROM mutation_jobs WHERE job_id = ? AND kind = 'provider_push'",
    )
    .bind(&key)
    .fetch_optional(&mut *conn)
    .await?;
    let push = match waiting {
        Some(raw) => push.over(QueuedPush::decode(raw)?.push),
        None => push.clone(),
    };
    sqlx::query(
        "INSERT INTO mutation_jobs (job_id, kind, status, started_at, data_json)
         VALUES (?1, 'provider_push', 'queued', ?2, ?3)
         ON CONFLICT(job_id) DO UPDATE SET
             started_at = excluded.started_at, data_json = excluded.data_json",
    )
    .bind(key)
    .bind(now.timestamp_millis())
    .bind(encode_json(&Stored {
        push,
        attempts: 0,
        last_error: None,
    })?)
    .execute(conn)
    .await?;
    Ok(())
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

    pub async fn finish_pushes(
        &self,
        sent: &[(QueuedPush, Option<MessageChange>)],
    ) -> Result<bool, sqlx::Error> {
        if sent.is_empty() {
            return Ok(false);
        }
        let now = Utc::now();
        let mut repaired = false;
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        for (queued, wanted) in sent {
            let done = sqlx::query("DELETE FROM mutation_jobs WHERE job_id = ? AND data_json = ?")
                .bind(key(&queued.push.message_id))
                .bind(&queued.raw)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                == 1;
            if let Some(wanted) = wanted.as_ref().filter(|_| done) {
                repaired |= write_message(&mut tx, wanted, now).await?;
            }
        }
        tx.commit().await?;
        Ok(repaired)
    }

    pub async fn fail_push(&self, queued: &QueuedPush, error: &str) -> Result<(), sqlx::Error> {
        let next = encode_json(&Stored {
            push: queued.push.clone(),
            attempts: queued.attempts.saturating_add(1),
            last_error: Some(error.to_string()),
        })?;
        sqlx::query("UPDATE mutation_jobs SET data_json = ? WHERE job_id = ? AND data_json = ?")
            .bind(next)
            .bind(key(&queued.push.message_id))
            .bind(&queued.raw)
            .execute(self.writer())
            .await?;
        Ok(())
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
            provider_id: "m1".into(),
            read: Some(true),
            add: Vec::new(),
            remove: vec!["INBOX".into()],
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
        store.finish_pushes(&[(in_flight, None)]).await.unwrap();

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
        store.fail_push(&queued, "offline").await.unwrap();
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
