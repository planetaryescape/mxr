//! Bounded upgrade of automatic tasks without replacing user-owned history.
use crate::{Store, TodoRecord};
use mxr_core::AccountId;

impl Store {
    /// Policy 13 split failed-payment notices from their polite remediation.
    /// Its exact source spans let projection adopt those identities without
    /// changing protected rows or their durable correction snapshots.
    pub async fn asks_before_payment_grouping(
        &self,
        answer: &mxr_core::asks::AskAssessment,
    ) -> Result<Option<mxr_core::asks::AskAssessment>, sqlx::Error> {
        let prior: Option<String> = sqlx::query_scalar("SELECT assessment_json FROM mail_assessments WHERE account_id=? AND message_id=? AND policy_version='asks-r2c-13'")
            .bind(answer.account_id.as_str()).bind(answer.message_id.as_str()).fetch_optional(self.reader()).await?;
        prior.map(|json| crate::decode_json(&json)).transpose()
    }

    /// The newest answer an earlier policy stored for this message. An answer
    /// too old to decode has no identity left to carry forward.
    pub async fn asks_before_current_policy(
        &self,
        answer: &mxr_core::asks::AskAssessment,
    ) -> Result<Option<mxr_core::asks::AskAssessment>, sqlx::Error> {
        let prior: Option<String> = sqlx::query_scalar("SELECT assessment_json FROM mail_assessments WHERE account_id=? AND message_id=? AND policy_version LIKE 'asks-r2c-%' AND policy_version != ? ORDER BY CAST(substr(policy_version, 10) AS INTEGER) DESC LIMIT 1")
            .bind(answer.account_id.as_str()).bind(answer.message_id.as_str()).bind(&answer.policy_version).fetch_optional(self.reader()).await?;
        Ok(prior.and_then(|json| crate::decode_json(&json).ok()))
    }

    /// A row this message wrote under the identity an earlier policy gave it
    /// becomes the row for the identity it has now. Only the message's own row
    /// moves: an older mail must not claim the row a later one wrote, because
    /// the two may turn out to be different accounts. When the new identity is
    /// already taken, the two rows are one bill, and the user's decision wins.
    pub async fn adopt_asks_reference_identity(
        &self,
        record: &TodoRecord,
        answer: &mxr_core::asks::AskAssessment,
        old_key: &str,
    ) -> Result<(), sqlx::Error> {
        let sql = format!("SELECT {} FROM todos WHERE account_id=? AND dedup_key=? AND source_message_id=? AND rules_version>=2 AND json_extract(field_sources, '$.asks_provenance.evidence') IS NOT NULL", crate::todos::SELECT_COLUMNS);
        let find_old = || {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .bind(record.account_id.as_str())
                .bind(old_key)
                .bind(answer.message_id.as_str())
        };
        if find_old().fetch_optional(self.reader()).await?.is_none() {
            return Ok(());
        }
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let current: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id=a.message_id AND m.account_id=a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id=m.account_id AND i.thread_id=m.thread_id WHERE a.message_id=?1 AND a.account_id=?2 AND a.policy_version=?3 AND a.input_fingerprint=?4 AND a.input_revision=i.effective_revision AND json_extract(a.assessment_json, '$.context_token')=?5)")
            .bind(answer.message_id.as_str()).bind(record.account_id.as_str()).bind(&answer.policy_version).bind(&answer.input_fingerprint)
            .bind(crate::asks_context_token().map_err(sqlx::Error::Io)?).fetch_one(&mut *tx).await?;
        if !current {
            return Ok(());
        }
        let Some(old) = find_old().fetch_optional(&mut *tx).await? else {
            return Ok(());
        };
        let old = crate::todos::row_to_todo(&old)?;
        let target_sql = format!(
            "SELECT {} FROM todos WHERE account_id=? AND dedup_key=?",
            crate::todos::SELECT_COLUMNS
        );
        let target = sqlx::query(sqlx::AssertSqlSafe(target_sql))
            .bind(record.account_id.as_str())
            .bind(&record.dedup_key)
            .fetch_optional(&mut *tx)
            .await?
            .map(|row| crate::todos::row_to_todo(&row))
            .transpose()?;
        let protected = |row: &TodoRecord| {
            row.user_touched()
                || matches!(
                    row.state,
                    crate::TodoState::Done | crate::TodoState::Dismissed
                )
        };
        let retire =
            "UPDATE todos SET dedup_key='asks-superseded|' || id, state='expired' WHERE id=?";
        match (protected(&old), target) {
            (false, None) => {
                sqlx::query("UPDATE todos SET dedup_key=? WHERE id=?")
                    .bind(&record.dedup_key)
                    .bind(&old.id)
                    .execute(&mut *tx)
                    .await?;
            }
            (false, Some(_)) => {
                sqlx::query(retire).bind(&old.id).execute(&mut *tx).await?;
            }
            (true, Some(target)) if protected(&target) => {}
            (true, target) => {
                if let Some(target) = target {
                    sqlx::query(retire)
                        .bind(&target.id)
                        .execute(&mut *tx)
                        .await?;
                }
                sqlx::query("INSERT INTO asks_legacy_links(todo_id, dedup_key) VALUES(?, ?) ON CONFLICT DO NOTHING")
                    .bind(&old.id).bind(&record.dedup_key).execute(&mut *tx).await?;
            }
        }
        if !protected(&old) {
            sqlx::query("DELETE FROM asks_legacy_links WHERE todo_id=?")
                .bind(&old.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Move automatic identities; alias protected history so its exact Undo survives.
    pub async fn adopt_asks_payment_identities(
        &self,
        record: &TodoRecord,
        answer: &mxr_core::asks::AskAssessment,
        legacy_keys: &[String],
    ) -> Result<(), sqlx::Error> {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM todos WHERE account_id=? AND dedup_key IN (SELECT value FROM json_each(?)))")
            .bind(record.account_id.as_str()).bind(crate::encode_json(&legacy_keys)?).fetch_one(self.reader()).await?;
        if !exists {
            return Ok(());
        }
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let current: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id=a.message_id AND m.account_id=a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id=m.account_id AND i.thread_id=m.thread_id WHERE a.message_id=?1 AND a.account_id=?2 AND a.policy_version=?3 AND a.input_fingerprint=?4 AND a.input_revision=i.effective_revision AND json_extract(a.assessment_json, '$.context_token')=?5)")
            .bind(answer.message_id.as_str()).bind(record.account_id.as_str()).bind(&answer.policy_version).bind(&answer.input_fingerprint)
            .bind(crate::asks_context_token().map_err(sqlx::Error::Io)?).fetch_one(&mut *tx).await?;
        if !current {
            return Ok(());
        }
        let sql = format!("SELECT {} FROM todos WHERE account_id=? AND dedup_key IN (SELECT value FROM json_each(?)) AND (currency IS ? OR (currency IS NULL AND ?)) AND rules_version>=2 AND json_extract(field_sources, '$.asks_provenance.evidence') IS NOT NULL ORDER BY created_at, id", crate::todos::SELECT_COLUMNS);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(record.account_id.as_str())
            .bind(crate::encode_json(&legacy_keys)?)
            .bind(&record.currency)
            .bind(legacy_keys.len() > 1)
            .fetch_all(&mut *tx)
            .await?;
        let prior = rows
            .iter()
            .map(crate::todos::row_to_todo)
            .collect::<Result<Vec<_>, _>>()?;
        let protected = |row: &&TodoRecord| {
            row.user_touched()
                || matches!(
                    row.state,
                    crate::TodoState::Done | crate::TodoState::Dismissed
                )
        };
        let saved: Vec<_> = prior.iter().filter(protected).collect();
        if !saved.is_empty() {
            for prior in saved {
                sqlx::query("INSERT INTO asks_legacy_links(todo_id, dedup_key) VALUES(?, ?) ON CONFLICT DO NOTHING")
                    .bind(&prior.id).bind(&record.dedup_key).execute(&mut *tx).await?;
            }
        } else if let Some(candidate) = prior
            .iter()
            .find(|row| row.state == crate::TodoState::Open)
            .or_else(|| prior.first())
        {
            sqlx::query("UPDATE todos SET dedup_key=? WHERE id=? AND NOT EXISTS (SELECT 1 FROM todos target WHERE target.account_id=? AND target.dedup_key=?)")
                .bind(&record.dedup_key).bind(&candidate.id).bind(record.account_id.as_str()).bind(&record.dedup_key).execute(&mut *tx).await?;
            for prior in &prior {
                sqlx::query("DELETE FROM asks_legacy_links WHERE todo_id=? AND dedup_key=?")
                    .bind(&prior.id)
                    .bind(&record.dedup_key)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Same email, same to-do. A key ends in its due period (`due:%Y-%m` or
    /// `sent:%Y-%m`), so a rescan that moves an item's date into another
    /// month asks for a key no row holds. When this email already made a row
    /// for the same item under another period, that row takes the new key,
    /// keeping its id, state, snooze and edits; the upsert then gives it the
    /// new date. `siblings` are the keys the email's other items hold now, so
    /// one email with two bills a month apart keeps both rows.
    pub async fn adopt_asks_same_source(
        &self,
        record: &TodoRecord,
        answer: &mxr_core::asks::AskAssessment,
        siblings: &[String],
    ) -> Result<(), sqlx::Error> {
        let Some((identity, period)) = record.dedup_key.rsplit_once('|') else {
            return Ok(());
        };
        if !record.dedup_key.starts_with("asks|")
            || !(period.starts_with("due:") || period.starts_with("sent:"))
            || record.account_id != answer.account_id
            || record.source_message_id.as_ref() != Some(&answer.message_id)
        {
            return Ok(());
        }
        let prefix = format!("{identity}|");
        let candidates: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, dedup_key FROM todos WHERE account_id=?1 AND source_message_id=?2 AND substr(dedup_key, 1, length(?3))=?3 AND instr(substr(dedup_key, length(?3)+1), '|')=0 AND (substr(dedup_key, length(?3)+1, 4)='due:' OR substr(dedup_key, length(?3)+1, 5)='sent:') AND dedup_key NOT IN (SELECT value FROM json_each(?4)) AND NOT EXISTS (SELECT 1 FROM todos t WHERE t.account_id=?1 AND t.dedup_key=?5) ORDER BY created_at, id LIMIT 2",
        )
        .bind(record.account_id.as_str())
        .bind(answer.message_id.as_str())
        .bind(&prefix)
        .bind(crate::encode_json(&siblings)?)
        .bind(&record.dedup_key)
        .fetch_all(self.reader())
        .await?;
        let [(id, old_key)] = candidates.as_slice() else {
            return Ok(());
        };
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let current: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id=a.message_id AND m.account_id=a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id=m.account_id AND i.thread_id=m.thread_id WHERE a.message_id=?1 AND a.account_id=?2 AND a.policy_version=?3 AND a.input_fingerprint=?4 AND a.input_revision=i.effective_revision AND json_extract(a.assessment_json, '$.context_token')=?5)")
            .bind(answer.message_id.as_str()).bind(record.account_id.as_str()).bind(&answer.policy_version).bind(&answer.input_fingerprint)
            .bind(crate::asks_context_token().map_err(sqlx::Error::Io)?).fetch_one(&mut *tx).await?;
        if !current {
            return Ok(());
        }
        sqlx::query("UPDATE todos SET dedup_key=?1 WHERE id=?2 AND account_id=?3 AND source_message_id=?4 AND dedup_key=?5 AND NOT EXISTS (SELECT 1 FROM todos t WHERE t.account_id=?3 AND t.dedup_key=?1)")
            .bind(&record.dedup_key)
            .bind(id)
            .bind(record.account_id.as_str())
            .bind(answer.message_id.as_str())
            .bind(old_key)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Manual/history rows stand on the user's decision. Automatic open rows
    /// stand only on the exact current stored answer that produced them.
    pub async fn fresh_asks_todos(
        &self,
        mut rows: Vec<TodoRecord>,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let mut accounts = std::collections::HashMap::<AccountId, Vec<mxr_core::MessageId>>::new();
        for row in &rows {
            if row.has_stored_asks() && row.state == crate::TodoState::Open && !row.user_touched() {
                if let Some(id) = &row.source_message_id {
                    accounts
                        .entry(row.account_id.clone())
                        .or_default()
                        .push(id.clone());
                }
            }
        }
        let mut current = std::collections::HashMap::new();
        for (account, ids) in accounts {
            current.extend(self.ask_freshness_for_messages(&account, &ids).await?);
        }
        rows.retain(|row| {
            if row.state != crate::TodoState::Open || row.user_touched() {
                return true;
            }
            if row.dedup_key.starts_with("alert|")
                || (row.kind == "renewal" && row.dedup_key.starts_with("record-renewal|"))
            {
                return true;
            }
            if row.rules_version < 2
                && matches!(row.origin.as_str(), "rule" | "schema" | "model" | "ics")
            {
                return false;
            }
            if !row.has_stored_asks() {
                return true;
            }
            let expected = serde_json::from_str::<serde_json::Value>(&row.field_sources)
                .ok()
                .and_then(|v| {
                    v.get("asks_fingerprint")
                        .and_then(|p| p.get("evidence"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                });
            row.source_message_id
                .as_ref()
                .and_then(|id| current.get(id))
                .is_some_and(|a| !a.pending_body && Some(&a.input_fingerprint) == expected.as_ref())
        });
        Ok(rows)
    }

    pub async fn is_non_person_mail_assessment(
        &self,
        account_id: &AccountId,
        message_id: &mxr_core::id::MessageId,
    ) -> Result<bool, sqlx::Error> {
        let non_person: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM mail_assessments a
                WHERE a.account_id = ?1
                  AND a.message_id = ?2
                  AND a.policy_version = ?3
                  AND (
                      json_extract(a.assessment_json, '$.home') != 'messages'
                      OR json_extract(a.assessment_json, '$.who') != 'person'
                  )
            )",
        )
        .bind(account_id.as_str())
        .bind(message_id.as_str())
        .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .fetch_one(self.reader())
        .await?;
        Ok(non_person)
    }

    pub async fn withdraw_non_person_other_asks_todos(
        &self,
        account_id: &AccountId,
    ) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE todos
             SET state = 'expired'
             WHERE account_id = ?1
               AND state = 'open'
               AND user_edited = 0
               AND scheduled_for IS NULL
               AND due_at IS NULL
               AND act_by_at IS NULL
               AND origin = 'rule'
               AND kind = 'other'
               AND dedup_key LIKE 'asks|other|%'
               AND EXISTS (
                   SELECT 1 FROM mail_assessments a
                   WHERE a.account_id = todos.account_id
                     AND a.message_id = todos.source_message_id
                     AND a.policy_version = ?2
                     AND (
                         json_extract(a.assessment_json, '$.home') != 'messages'
                         OR json_extract(a.assessment_json, '$.who') != 'person'
                     )
               )",
        )
        .bind(account_id.as_str())
        .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .execute(self.writer())
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn withdraw_asks_todos(
        &self,
        answer: &mxr_core::asks::AskAssessment,
        quotes: &[String],
    ) -> Result<(), sqlx::Error> {
        if answer.pending_body {
            return Ok(());
        }
        sqlx::query("UPDATE todos SET state = CASE WHEN kind = 'promise' AND ?6 = 0 THEN 'dismissed' ELSE 'expired' END WHERE account_id = ?1 AND source_message_id = ?2 AND json_extract(field_sources, '$.asks_fingerprint.evidence') IS NOT NULL AND kind != 'rsvp' AND dedup_key NOT LIKE 'alert|%' AND state = 'open' AND user_edited = 0 AND scheduled_for IS NULL AND NOT EXISTS (SELECT 1 FROM contact_commitments c WHERE c.id=todos.commitment_id AND c.account_id=todos.account_id AND c.by_when_source='user') AND reason NOT IN (SELECT value FROM json_each(?3)) AND EXISTS (SELECT 1 FROM mail_assessments a JOIN messages m ON m.id = a.message_id AND m.account_id = a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id WHERE a.message_id = ?2 AND a.account_id = ?1 AND a.policy_version = ?4 AND a.input_fingerprint = ?5 AND a.input_revision = i.effective_revision)")
            .bind(answer.account_id.as_str()).bind(answer.message_id.as_str()).bind(crate::encode_json(&quotes)?).bind(mxr_core::asks::ASKS_POLICY_VERSION).bind(&answer.input_fingerprint).bind(answer.facts.owner_authored).execute(self.writer()).await?;
        Ok(())
    }

    pub async fn legacy_asks_todos(
        &self,
        account: &AccountId,
    ) -> Result<Vec<TodoRecord>, sqlx::Error> {
        let sql = format!("SELECT {} FROM todos WHERE account_id = ? AND rules_version < 2 AND origin IN ('rule', 'schema', 'model', 'ics') AND NOT (kind = 'renewal' AND dedup_key LIKE 'record-renewal|%') AND (source_message_id IS NULL OR EXISTS (SELECT 1 FROM bodies b WHERE b.message_id = todos.source_message_id AND (b.text_plain IS NOT NULL OR b.text_html IS NOT NULL)) OR EXISTS (SELECT 1 FROM calendar_invites c WHERE c.message_id = todos.source_message_id)) ORDER BY id LIMIT 100", crate::todos::SELECT_COLUMNS);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account.as_str())
            .fetch_all(self.reader())
            .await?;
        rows.iter().map(crate::todos::row_to_todo).collect()
    }

    pub async fn upgrade_asks_todo(
        &self,
        before: &TodoRecord,
        replacement: Option<&TodoRecord>,
        source: Option<&mxr_core::asks::AskAssessment>,
        ambiguous_keys: &[String],
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        if let Some(source) = source {
            if source.account_id != before.account_id
                || before.source_message_id.as_ref() != Some(&source.message_id)
            {
                return Err(sqlx::Error::Protocol(
                    "legacy to-do source does not match assessment".into(),
                ));
            }
            let current: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mail_assessments a JOIN messages m ON m.id = a.message_id AND m.account_id = a.account_id JOIN assessment_effective_thread_inputs i ON i.account_id = m.account_id AND i.thread_id = m.thread_id WHERE a.message_id = ? AND a.account_id = ? AND a.policy_version = ? AND a.input_fingerprint = ? AND a.input_revision = i.effective_revision AND json_extract(a.assessment_json, '$.context_token') = ?)")
                .bind(source.message_id.as_str()).bind(before.account_id.as_str()).bind(mxr_core::asks::ASKS_POLICY_VERSION).bind(&source.input_fingerprint).bind(crate::asks_context_token().map_err(sqlx::Error::Io)?).fetch_one(&mut *tx).await?;
            if !current {
                tx.rollback().await?;
                return Ok(false);
            }
        } else if before.source_message_id.is_some() {
            tx.rollback().await?;
            return Ok(false);
        }
        let sql = format!(
            "SELECT {} FROM todos WHERE id = ?",
            crate::todos::SELECT_COLUMNS
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&before.id)
            .fetch_one(&mut *tx)
            .await?;
        if crate::todos::row_to_todo(&row)? != *before {
            tx.rollback().await?;
            return Ok(false);
        }
        if let Some(source) = source {
            sqlx::query("INSERT INTO asks_projection_outbox(message_id, account_id, input_revision, input_fingerprint, context_token) SELECT message_id, account_id, input_revision, input_fingerprint, ?3 FROM mail_assessments WHERE message_id = ?1 AND policy_version = ?2 ON CONFLICT(message_id) DO UPDATE SET input_revision = excluded.input_revision, input_fingerprint = excluded.input_fingerprint, context_token = excluded.context_token")
                .bind(source.message_id.as_str()).bind(mxr_core::asks::ASKS_POLICY_VERSION).bind(&source.context_token).execute(&mut *tx).await?;
        }
        if !ambiguous_keys.is_empty()
            && (before.user_touched()
                || matches!(
                    before.state,
                    crate::TodoState::Done | crate::TodoState::Dismissed
                ))
        {
            for key in ambiguous_keys {
                sqlx::query("INSERT INTO asks_legacy_links(todo_id, dedup_key) VALUES(?, ?) ON CONFLICT DO NOTHING")
                    .bind(&before.id).bind(key).execute(&mut *tx).await?;
            }
        }
        if let Some(replacement) = replacement {
            let sql = format!(
                "SELECT {} FROM todos WHERE account_id = ? AND dedup_key = ? AND id != ?",
                crate::todos::SELECT_COLUMNS
            );
            if let Some(row) = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(before.account_id.as_str())
                .bind(&replacement.dedup_key)
                .bind(&before.id)
                .fetch_optional(&mut *tx)
                .await?
            {
                let other = crate::todos::row_to_todo(&row)?;
                let protected = |r: &TodoRecord| {
                    r.user_touched()
                        || matches!(
                            r.state,
                            crate::TodoState::Done | crate::TodoState::Dismissed
                        )
                };
                if protected(before) && !protected(&other) {
                    sqlx::query("UPDATE todos SET dedup_key = ?, state = 'expired', rules_version = 2 WHERE id = ?")
                        .bind(format!("asks-superseded|{}", other.id)).bind(&other.id).execute(&mut *tx).await?;
                } else {
                    sqlx::query("UPDATE todos SET rules_version = 2, state = CASE WHEN state = 'open' AND user_edited = 0 AND scheduled_for IS NULL THEN 'expired' ELSE state END WHERE id = ?")
                        .bind(&before.id).execute(&mut *tx).await?;
                    tx.commit().await?;
                    return Ok(true);
                }
            }
            let mut fields: serde_json::Map<String, serde_json::Value> =
                crate::decode_json(&before.field_sources)?;
            let source_fields: serde_json::Map<String, serde_json::Value> =
                crate::decode_json(&replacement.field_sources)?;
            for key in ["asks_fingerprint", "asks_provenance", "quote", "requester"] {
                if let Some(value) = source_fields.get(key) {
                    fields.insert(key.into(), value.clone());
                }
            }
            sqlx::query("UPDATE todos SET dedup_key = ?, rules_version = 2, reason = ?, field_sources = ? WHERE id = ?")
                .bind(&replacement.dedup_key).bind(&replacement.reason).bind(crate::encode_json(&fields)?).bind(&before.id).execute(&mut *tx).await?;
        } else {
            sqlx::query("UPDATE todos SET rules_version = 2, state = CASE WHEN state = 'open' AND user_edited = 0 AND scheduled_for IS NULL THEN 'expired' ELSE state END WHERE id = ?")
                .bind(&before.id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }
}
