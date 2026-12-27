//! Persistent bounded replay; readers never acknowledge projection work.
use crate::{decode_id, Store};
use mxr_core::{asks::ASKS_POLICY_VERSION, AccountId, MessageId};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct AsksProjection {
    pub message_id: MessageId,
    account_id: AccountId,
    input_fingerprint: String,
    context_token: String,
    pub revision: i64,
}

impl Store {
    pub async fn pending_asks_projections(
        &self,
        account: &AccountId,
    ) -> Result<Vec<AsksProjection>, sqlx::Error> {
        let context = crate::asks_context_token().map_err(sqlx::Error::Io)?;
        let rows: Vec<(String, String, i64)> = sqlx::query_as("SELECT o.message_id, o.input_fingerprint, o.input_revision FROM asks_projection_outbox o JOIN mail_assessments a ON a.message_id = o.message_id AND a.account_id = o.account_id AND a.policy_version = ?2 AND a.input_revision = o.input_revision AND a.input_fingerprint = o.input_fingerprint JOIN messages m ON m.id = o.message_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id AND i.effective_revision = o.input_revision WHERE o.account_id = ?1 AND o.context_token = ?3 AND json_extract(a.assessment_json, '$.pending_body') = 0 ORDER BY o.message_id LIMIT 100")
            .bind(account.as_str()).bind(ASKS_POLICY_VERSION).bind(&context).fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(id, input_fingerprint, revision)| {
                Ok(AsksProjection {
                    message_id: decode_id(&id)?,
                    account_id: account.clone(),
                    input_fingerprint,
                    context_token: context.clone(),
                    revision,
                })
            })
            .collect()
    }

    /// One commit for the whole batch: a commit for each email made the disk
    /// flush the slowest part of the first sort.
    pub async fn acknowledge_asks_projections(
        &self,
        tickets: &[AsksProjection],
    ) -> Result<HashSet<MessageId>, sqlx::Error> {
        if tickets.is_empty() {
            return Ok(HashSet::new());
        }
        let context = crate::asks_context_token().map_err(sqlx::Error::Io)?;
        let mut acknowledged = HashSet::new();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        for ticket in tickets {
            let result = sqlx::query("DELETE FROM asks_projection_outbox WHERE message_id = ?1 AND account_id = ?2 AND input_fingerprint = ?3 AND context_token = ?4 AND context_token = ?5 AND input_revision = ?7 AND EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id = a.message_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id WHERE a.message_id = ?1 AND a.account_id = ?2 AND a.policy_version = ?6 AND a.input_fingerprint = ?3 AND a.input_revision = i.effective_revision AND a.input_revision = asks_projection_outbox.input_revision)")
                .bind(ticket.message_id.as_str()).bind(ticket.account_id.as_str()).bind(&ticket.input_fingerprint).bind(&ticket.context_token).bind(&context).bind(ASKS_POLICY_VERSION).bind(ticket.revision).execute(&mut *tx).await?;
            if result.rows_affected() > 0 {
                acknowledged.insert(ticket.message_id.clone());
            }
        }
        tx.commit().await?;
        Ok(acknowledged)
    }
}
