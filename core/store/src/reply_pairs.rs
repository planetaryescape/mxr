use crate::decode_id;
use chrono::{Datelike, NaiveTime, TimeZone, Utc, Weekday};
use mxr_core::id::{AccountId, MessageId};
use mxr_core::types::*;
use std::collections::{HashMap, HashSet};

impl super::Store {
    /// Build the reply's pair from the reply's direction as stored when this
    /// runs, inside the writer transaction. Sync writes the envelope and then
    /// calls this, and a repair can land between the two. Building from the
    /// direction sync computed earlier would overwrite the repaired pair.
    /// Returns `Ok(true)` if a pair exists after the call, `Ok(false)` if the
    /// parent is not stored yet (the reply is left on the pending queue).
    pub async fn try_create_reply_pair(&self, reply: &Envelope) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let reply_id = reply.id.as_str();
        Self::reseat_reply_pair_tx(&mut tx, &reply_id).await?;
        let linked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM reply_pairs WHERE reply_message_id = ?)",
        )
        .bind(reply_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(linked)
    }

    /// One-shot backfill that scans every classified message with an
    /// `in_reply_to` header and creates `reply_pairs` rows for those whose
    /// parent already lives in the local store. Idempotent via
    /// `INSERT OR IGNORE`; called by `mxr doctor --rebuild-analytics`.
    /// Returns the number of new pairs.
    pub async fn backfill_reply_pairs_from_messages(&self) -> Result<u32, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let result = sqlx::query(PAIR_BACKFILL_SQL).execute(&mut *tx).await?;
        Self::mark_all_replied_parents_answered_tx(&mut tx).await?;
        tx.commit().await?;
        Ok(result.rows_affected() as u32)
    }

    async fn mark_replied_parent_answered_tx(
        tx: &mut sqlx::SqliteConnection,
        reply_id: &str,
    ) -> Result<(), sqlx::Error> {
        let answered_bit = MessageFlags::ANSWERED.bits() as i64;
        let draft_bit = MessageFlags::DRAFT.bits() as i64;
        sqlx::query(
            "INSERT OR IGNORE INTO search_reindex_pending (message_id, marked_at)
             SELECT m.id, CAST(strftime('%s', 'now') AS INTEGER)
             FROM reply_pairs p
             JOIN messages m ON m.id = p.parent_message_id
             JOIN messages r ON r.id = p.reply_message_id
             WHERE p.reply_message_id = ?1
               AND p.direction = 'i_replied'
               AND (r.flags & ?3) = 0
               AND (m.flags & ?2) = 0",
        )
        .bind(reply_id)
        .bind(answered_bit)
        .bind(draft_bit)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE messages
             SET flags = flags | ?2
             WHERE id IN (
                 SELECT p.parent_message_id
                 FROM reply_pairs p
                 JOIN messages r ON r.id = p.reply_message_id
                 WHERE p.reply_message_id = ?1
                   AND p.direction = 'i_replied'
                   AND (r.flags & ?3) = 0
             )
               AND (flags & ?2) = 0",
        )
        .bind(reply_id)
        .bind(answered_bit)
        .bind(draft_bit)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    async fn mark_all_replied_parents_answered_tx(
        tx: &mut sqlx::SqliteConnection,
    ) -> Result<(), sqlx::Error> {
        let answered_bit = MessageFlags::ANSWERED.bits() as i64;
        let draft_bit = MessageFlags::DRAFT.bits() as i64;
        sqlx::query(
            "INSERT OR IGNORE INTO search_reindex_pending (message_id, marked_at)
             SELECT m.id, CAST(strftime('%s', 'now') AS INTEGER)
             FROM reply_pairs p
             JOIN messages m ON m.id = p.parent_message_id
             JOIN messages r ON r.id = p.reply_message_id
             WHERE p.direction = 'i_replied'
               AND (r.flags & ?2) = 0
               AND (m.flags & ?1) = 0",
        )
        .bind(answered_bit)
        .bind(draft_bit)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE messages
             SET flags = flags | ?1
             WHERE id IN (
                 SELECT p.parent_message_id
                 FROM reply_pairs p
                 JOIN messages r ON r.id = p.reply_message_id
                 WHERE p.direction = 'i_replied'
                   AND (r.flags & ?2) = 0
             )
               AND (flags & ?1) = 0",
        )
        .bind(answered_bit)
        .bind(draft_bit)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    pub async fn sync_answered_flags_for_batch(
        &self,
        account_id: &AccountId,
        envelopes: &[Envelope],
        native_threading: bool,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        if envelopes.is_empty() {
            return Ok(Vec::new());
        }
        let answered_bit = MessageFlags::ANSWERED.bits() as i64;
        let sent_bit = MessageFlags::SENT.bits() as i64;
        let draft_bit = MessageFlags::DRAFT.bits() as i64;
        let account = account_id.as_str();

        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let mut answered_ids = Vec::new();
        let mut seen = HashSet::new();

        for envelope in envelopes {
            if envelope.flags.contains(MessageFlags::DRAFT) {
                continue;
            }
            let is_outbound = if envelope.flags.contains(MessageFlags::SENT) {
                true
            } else {
                let direction: Option<String> =
                    sqlx::query_scalar("SELECT direction FROM messages WHERE id = ?")
                        .bind(envelope.id.as_str())
                        .fetch_optional(&mut *tx)
                        .await?;
                direction.as_deref() == Some("outbound")
            };
            if !is_outbound {
                continue;
            }

            let reply_id = envelope.id.as_str();
            let mut matched_parent_id: Option<String> = None;
            let in_reply_to_norm = mxr_core::text::normalize_optional_message_id_header(
                envelope.in_reply_to.as_deref(),
            );
            let normalized_refs: Vec<String> = envelope
                .references
                .iter()
                .filter_map(|reference| {
                    mxr_core::text::normalize_optional_message_id_header(Some(reference))
                })
                .collect();

            if let Some(in_reply_to_norm) = in_reply_to_norm.as_deref() {
                matched_parent_id = sqlx::query_scalar(
                    "SELECT p.id
                     FROM messages p
                     WHERE p.account_id = ?1
                       AND p.message_id_header_norm = ?2
                       AND p.id != ?3
                     ORDER BY
                       CASE WHEN p.thread_id = ?4 THEN 0 ELSE 1 END,
                       p.date ASC,
                       p.id ASC
                     LIMIT 1",
                )
                .bind(&account)
                .bind(in_reply_to_norm)
                .bind(&reply_id)
                .bind(envelope.thread_id.as_str())
                .fetch_optional(&mut *tx)
                .await?;
            } else if !normalized_refs.is_empty() {
                for ref_norm in normalized_refs.iter().rev() {
                    if let Some(parent_id) = sqlx::query_scalar::<_, String>(
                        "SELECT p.id
                         FROM messages p
                         WHERE p.account_id = ?1
                           AND p.message_id_header_norm = ?2
                           AND p.id != ?3
                         ORDER BY
                           CASE WHEN p.thread_id = ?4 THEN 0 ELSE 1 END,
                           p.date ASC,
                           p.id ASC
                         LIMIT 1",
                    )
                    .bind(&account)
                    .bind(ref_norm)
                    .bind(&reply_id)
                    .bind(envelope.thread_id.as_str())
                    .fetch_optional(&mut *tx)
                    .await?
                    {
                        matched_parent_id = Some(parent_id);
                        break;
                    }
                }
            } else if native_threading {
                matched_parent_id = sqlx::query_scalar(
                    "SELECT p.id
                     FROM messages p
                     WHERE p.account_id = ?1
                       AND p.thread_id = ?2
                       AND p.id != ?3
                       AND p.date <= ?4
                       AND (p.flags & ?5) = 0
                       AND (p.flags & ?6) = 0
                       AND p.direction != 'outbound'
                     ORDER BY p.date DESC, p.id DESC
                     LIMIT 1",
                )
                .bind(&account)
                .bind(envelope.thread_id.as_str())
                .bind(&reply_id)
                .bind(envelope.date.timestamp())
                .bind(sent_bit)
                .bind(draft_bit)
                .fetch_optional(&mut *tx)
                .await?;
            }

            if let Some(parent_id_str) = matched_parent_id {
                let updated = sqlx::query(
                    "UPDATE messages SET flags = flags | ?1 WHERE id = ?2 AND (flags & ?1) = 0",
                )
                .bind(answered_bit)
                .bind(&parent_id_str)
                .execute(&mut *tx)
                .await?;
                let needs_reindex = if updated.rows_affected() > 0 {
                    sqlx::query(
                        "INSERT OR IGNORE INTO search_reindex_pending (message_id, marked_at)
                         VALUES (?1, CAST(strftime('%s', 'now') AS INTEGER))",
                    )
                    .bind(&parent_id_str)
                    .execute(&mut *tx)
                    .await?;
                    true
                } else {
                    sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM search_reindex_pending WHERE message_id = ?1)",
                    )
                    .bind(&parent_id_str)
                    .fetch_one(&mut *tx)
                    .await?
                };
                if needs_reindex {
                    let parent_id: MessageId = decode_id(&parent_id_str)?;
                    if seen.insert(parent_id.clone()) {
                        answered_ids.push(parent_id);
                    }
                }
            }
        }

        struct RefReplyIndex {
            replies: Vec<(String, Vec<String>)>,
            by_ref: HashMap<String, Vec<usize>>,
        }
        let mut ref_reply_index: Option<RefReplyIndex> = None;

        for envelope in envelopes {
            if envelope.flags.contains(MessageFlags::ANSWERED) {
                continue;
            }
            let message_id_str = envelope.id.as_str();
            let message_id_norm = mxr_core::text::normalize_optional_message_id_header(
                envelope.message_id_header.as_deref(),
            );

            let has_reply_pair: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1
                    FROM reply_pairs p
                    JOIN messages r ON r.id = p.reply_message_id
                    WHERE p.parent_message_id = ?1
                      AND p.direction = 'i_replied'
                      AND (r.flags & ?2) = 0
                 )",
            )
            .bind(&message_id_str)
            .bind(draft_bit)
            .fetch_one(&mut *tx)
            .await?;

            let mut has_header_reply = if has_reply_pair {
                true
            } else if let Some(norm) = message_id_norm.as_deref() {
                sqlx::query_scalar(
                    "SELECT EXISTS(
                        SELECT 1 FROM messages r
                        WHERE r.account_id = ?1
                          AND r.in_reply_to_norm = ?2
                          AND r.id != ?3
                          AND (r.direction = 'outbound' OR (r.flags & ?4) != 0)
                          AND (r.flags & ?5) = 0
                     )",
                )
                .bind(&account)
                .bind(norm)
                .bind(&message_id_str)
                .bind(sent_bit)
                .bind(draft_bit)
                .fetch_one(&mut *tx)
                .await?
            } else {
                false
            };

            if !has_header_reply {
                if let Some(norm) = message_id_norm.as_deref() {
                    let index = match ref_reply_index.as_ref() {
                        Some(index) => index,
                        None => {
                            let ref_candidates: Vec<(String, String)> = sqlx::query_as(
                                "SELECT r.id, r.reference_headers
                                 FROM messages r
                                 WHERE r.account_id = ?1
                                   AND r.in_reply_to_norm IS NULL
                                   AND r.reference_headers IS NOT NULL
                                   AND r.reference_headers != '[]'
                                   AND (r.direction = 'outbound' OR (r.flags & ?2) != 0)
                                   AND (r.flags & ?3) = 0",
                            )
                            .bind(&account)
                            .bind(sent_bit)
                            .bind(draft_bit)
                            .fetch_all(&mut *tx)
                            .await?;

                            let mut replies: Vec<(String, Vec<String>)> = Vec::new();
                            let mut by_ref: HashMap<String, Vec<usize>> = HashMap::new();
                            for (reply_id, raw_refs) in ref_candidates {
                                let Ok(refs) = serde_json::from_str::<Vec<String>>(&raw_refs)
                                else {
                                    continue;
                                };
                                let normalized: Vec<String> = refs
                                    .iter()
                                    .filter_map(|reference| {
                                        mxr_core::text::normalize_optional_message_id_header(Some(
                                            reference,
                                        ))
                                    })
                                    .collect();
                                if normalized.is_empty() {
                                    continue;
                                }
                                let reply_idx = replies.len();
                                let mut seen_refs = HashSet::new();
                                for ref_norm in &normalized {
                                    if seen_refs.insert(ref_norm.as_str()) {
                                        by_ref.entry(ref_norm.clone()).or_default().push(reply_idx);
                                    }
                                }
                                replies.push((reply_id, normalized));
                            }
                            ref_reply_index.insert(RefReplyIndex { replies, by_ref })
                        }
                    };

                    if let Some(candidate_indices) = index.by_ref.get(norm) {
                        'ref_replies: for &reply_idx in candidate_indices {
                            let (reply_id, normalized_refs) = &index.replies[reply_idx];
                            if reply_id == &message_id_str {
                                continue;
                            }
                            for ref_norm in normalized_refs.iter().rev() {
                                if ref_norm == norm {
                                    has_header_reply = true;
                                    break 'ref_replies;
                                }
                                let later_parent_exists: bool = sqlx::query_scalar(
                                    "SELECT EXISTS(
                                        SELECT 1 FROM messages p
                                        WHERE p.account_id = ?1
                                          AND p.message_id_header_norm = ?2
                                          AND p.id != ?3
                                     )",
                                )
                                .bind(&account)
                                .bind(ref_norm)
                                .bind(reply_id)
                                .fetch_one(&mut *tx)
                                .await?;
                                if later_parent_exists {
                                    break;
                                }
                            }
                        }
                    }
                }
            }

            let has_thread_reply = if has_header_reply
                || !native_threading
                || envelope.flags.contains(MessageFlags::SENT)
                || envelope.flags.contains(MessageFlags::DRAFT)
            {
                false
            } else {
                sqlx::query_scalar(
                    "SELECT EXISTS(
                        SELECT 1 FROM messages r
                        WHERE r.account_id = ?1
                          AND r.thread_id = ?2
                          AND r.id != ?3
                          AND r.date >= ?4
                          AND r.in_reply_to_norm IS NULL
                          AND (r.reference_headers IS NULL OR r.reference_headers = '[]')
                          AND (r.direction = 'outbound' OR (r.flags & ?5) != 0)
                          AND (r.flags & ?6) = 0
                     )",
                )
                .bind(&account)
                .bind(envelope.thread_id.as_str())
                .bind(&message_id_str)
                .bind(envelope.date.timestamp())
                .bind(sent_bit)
                .bind(draft_bit)
                .fetch_one(&mut *tx)
                .await?
            };

            if has_reply_pair || has_header_reply || has_thread_reply {
                let updated = sqlx::query(
                    "UPDATE messages SET flags = flags | ?1 WHERE id = ?2 AND (flags & ?1) = 0",
                )
                .bind(answered_bit)
                .bind(&message_id_str)
                .execute(&mut *tx)
                .await?;
                if updated.rows_affected() > 0 {
                    sqlx::query(
                        "INSERT OR IGNORE INTO search_reindex_pending (message_id, marked_at)
                         VALUES (?1, CAST(strftime('%s', 'now') AS INTEGER))",
                    )
                    .bind(&message_id_str)
                    .execute(&mut *tx)
                    .await?;
                }
                if seen.insert(envelope.id.clone()) {
                    answered_ids.push(envelope.id.clone());
                }
            }
        }

        tx.commit().await?;
        Ok(answered_ids)
    }

    /// Rebuild one stored reply's pair from its current direction, inside the
    /// caller's transaction. A reply whose parent is not stored yet goes back
    /// on the pending queue, as sync leaves it.
    pub(crate) async fn reseat_reply_pair_tx(
        tx: &mut sqlx::SqliteConnection,
        reply_id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM reply_pairs WHERE reply_message_id = ?")
            .bind(reply_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(PAIR_FOR_REPLY_SQL)
            .bind(reply_id)
            .execute(&mut *tx)
            .await?;
        Self::mark_replied_parent_answered_tx(tx, reply_id).await?;
        let window: Option<(i64, i64)> = sqlx::query_as(
            "SELECT parent_received_at, replied_at FROM reply_pairs WHERE reply_message_id = ?",
        )
        .bind(reply_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((start, end)) = window {
            sqlx::query(
                "UPDATE reply_pairs SET business_hours_latency_seconds = ?
                 WHERE reply_message_id = ?",
            )
            .bind(compute_business_hours_seconds(start, end))
            .bind(reply_id)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "DELETE FROM reply_pair_pending
             WHERE reply_message_id = ?1
               AND EXISTS (SELECT 1 FROM reply_pairs WHERE reply_message_id = ?1)",
        )
        .bind(reply_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT OR IGNORE INTO reply_pair_pending
                (reply_message_id, in_reply_to_header, account_id, created_at)
             SELECT id, in_reply_to, account_id, strftime('%s', 'now')
             FROM messages
             WHERE id = ?1 AND in_reply_to IS NOT NULL AND in_reply_to != ''
               AND direction IN ('inbound', 'outbound')
               AND NOT EXISTS (SELECT 1 FROM reply_pairs WHERE reply_message_id = ?1)",
        )
        .bind(reply_id)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    /// Park a reply for later resolution when the parent isn't available yet.
    /// Backfill `business_hours_latency_seconds` on rows where it's still null.
    /// Cheap idempotent UPDATE per row using the pure helper. Called by the
    /// reconciler loop and `mxr doctor --rebuild-analytics`.
    pub async fn backfill_business_hours_latency(&self) -> Result<u32, sqlx::Error> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            r#"SELECT reply_message_id, parent_received_at, replied_at
               FROM reply_pairs
               WHERE business_hours_latency_seconds IS NULL"#,
        )
        .fetch_all(self.reader())
        .await?;
        let mut updated = 0u32;
        for (id, start, end) in rows {
            let secs = compute_business_hours_seconds(start, end);
            sqlx::query!(
                "UPDATE reply_pairs SET business_hours_latency_seconds = ?
                 WHERE reply_message_id = ?",
                secs,
                id,
            )
            .execute(self.writer())
            .await?;
            updated += 1;
        }
        Ok(updated)
    }

    pub async fn enqueue_reply_pair_pending(&self, reply: &Envelope) -> Result<(), sqlx::Error> {
        let in_reply_to = match reply.in_reply_to.as_deref() {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => return Ok(()),
        };
        let reply_id_str = reply.id.as_str();
        let account_id_str = reply.account_id.as_str();
        let now = chrono::Utc::now().timestamp();
        sqlx::query!(
            "INSERT INTO reply_pair_pending
                (reply_message_id, in_reply_to_header, account_id, created_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(reply_message_id) DO UPDATE SET
                in_reply_to_header = excluded.in_reply_to_header,
                created_at = excluded.created_at",
            reply_id_str,
            in_reply_to,
            account_id_str,
            now,
        )
        .execute(self.writer())
        .await?;
        Ok(())
    }

    /// Resolve the pending rows whose parent is now stored; others are not
    /// touched. Returns the count migrated. Each row is rebuilt in its own
    /// transaction from the reply's stored direction, so a repair that lands
    /// while the queue is walked is not overwritten. Idempotent and crash-safe.
    pub async fn reconcile_reply_pair_pending(&self) -> Result<u32, sqlx::Error> {
        let pending: Vec<String> = sqlx::query_scalar(RESOLVABLE_REPLIES_SQL)
            .fetch_all(self.reader())
            .await?;
        let mut migrated = 0u32;
        for reply_id in pending {
            let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
            Self::reseat_reply_pair_tx(&mut tx, &reply_id).await?;
            let linked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM reply_pairs WHERE reply_message_id = ?)",
            )
            .bind(&reply_id)
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            if linked {
                migrated += 1;
            }
        }
        Ok(migrated)
    }

    /// Rebuild every pair of `account_id` whose recorded direction or
    /// counterparty disagrees with its reply's stored direction, inside the
    /// caller's transaction. Covers pairs a late writer put back with an old
    /// classification, which the flip itself never sees. Returns the count.
    pub(crate) async fn reseat_mismatched_pairs_tx(
        tx: &mut sqlx::SqliteConnection,
        account_id: &str,
    ) -> Result<u32, sqlx::Error> {
        let stale: Vec<String> = sqlx::query_scalar(
            r#"SELECT p.reply_message_id
               FROM reply_pairs p
               JOIN messages reply ON reply.id = p.reply_message_id
               JOIN messages parent ON parent.id = p.parent_message_id
               WHERE reply.account_id = ?1
                 AND reply.direction IN ('inbound', 'outbound')
                 AND (
                     p.direction != CASE WHEN reply.direction = 'outbound'
                                         THEN 'i_replied' ELSE 'they_replied' END
                  OR p.counterparty_email != CASE WHEN reply.direction = 'outbound'
                                                  THEN parent.from_email
                                                  ELSE COALESCE(json_extract(parent.to_addrs, '$[0].email'), '')
                                             END
                 )"#,
        )
        .bind(account_id)
        .fetch_all(&mut *tx)
        .await?;
        for reply_id in &stale {
            Self::reseat_reply_pair_tx(tx, reply_id).await?;
        }
        Ok(stale.len() as u32)
    }
}

/// Compute business-hours seconds between two unix timestamps using the
/// default schedule (Monday–Friday, 09:00–17:00 UTC). Pure function — easily
/// unit-testable and the canonical building block for `mxr response-time
/// --working-hours`.
///
/// Time zones: this works in UTC. Slice 14's plan says local-time is the
/// eventual default, but UTC keeps the pure function deterministic and
/// independent of the host's TZ database. Localization is a follow-up.
pub fn compute_business_hours_seconds(start_unix: i64, end_unix: i64) -> i64 {
    if end_unix <= start_unix {
        return 0;
    }
    let start = Utc.timestamp_opt(start_unix, 0).single();
    let end = Utc.timestamp_opt(end_unix, 0).single();
    let (Some(start), Some(end)) = (start, end) else {
        return 0;
    };

    let business_open = NaiveTime::from_hms_opt(9, 0, 0).expect("09:00:00 is a valid time literal");
    let business_close =
        NaiveTime::from_hms_opt(17, 0, 0).expect("17:00:00 is a valid time literal");

    let mut total: i64 = 0;
    let mut cursor_date = start.date_naive();
    let end_date = end.date_naive();

    while cursor_date <= end_date {
        if matches!(cursor_date.weekday(), Weekday::Sat | Weekday::Sun) {
            cursor_date = cursor_date.succ_opt().expect("date overflow");
            continue;
        }
        let day_open = Utc
            .from_utc_datetime(&cursor_date.and_time(business_open))
            .timestamp();
        let day_close = Utc
            .from_utc_datetime(&cursor_date.and_time(business_close))
            .timestamp();

        let window_start = day_open.max(start_unix);
        let window_end = day_close.min(end_unix);
        if window_end > window_start {
            total += window_end - window_start;
        }
        cursor_date = cursor_date.succ_opt().expect("date overflow");
    }
    total
}

/// Pull the first `email` field out of the JSON-encoded `to_addrs` array on
/// `messages`. Best-effort — if the JSON is malformed or empty, returns None.
pub(crate) fn first_recipient_email(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let arr = value.as_array()?;
    let first = arr.first()?;
    first
        .get("email")
        .and_then(|v| v.as_str())
        .map(std::string::ToString::to_string)
}

/// Builds `reply_pairs` rows from stored replies, using their stored direction.
/// The tail restricts it: none for the backfill, `reply.id = ?1` for one reply.
/// The one-reply form keeps SQLite on the `messages.id` index, which an
/// optional `?1 IS NULL OR` filter defeats.
macro_rules! pair_from_stored_reply_sql {
    ($tail:literal) => {
        concat!(
            "INSERT OR IGNORE INTO reply_pairs (
        reply_message_id, parent_message_id, account_id,
        counterparty_email, direction,
        parent_received_at, replied_at, latency_seconds,
        business_hours_latency_seconds, created_at
    )
    SELECT
        reply.id,
        parent.id,
        reply.account_id,
        CASE
            WHEN reply.direction = 'outbound' THEN parent.from_email
            ELSE COALESCE(json_extract(parent.to_addrs, '$[0].email'), '')
        END,
        CASE
            WHEN reply.direction = 'outbound' THEN 'i_replied'
            ELSE 'they_replied'
        END,
        parent.date,
        reply.date,
        MAX(reply.date - parent.date, 0),
        NULL,
        strftime('%s', 'now')
    FROM messages reply
    JOIN messages parent
        ON parent.id = (
            SELECT p.id
            FROM messages p
            WHERE p.account_id = reply.account_id
              AND p.message_id_header_norm = reply.in_reply_to_norm
              AND p.id != reply.id
            ORDER BY
              CASE WHEN p.message_id_header = reply.in_reply_to THEN 0 ELSE 1 END,
              CASE WHEN p.thread_id = reply.thread_id THEN 0 ELSE 1 END,
              p.date ASC,
              p.id ASC
            LIMIT 1
        )
    WHERE reply.in_reply_to_norm IS NOT NULL
        AND reply.direction IN ('inbound', 'outbound')",
            $tail
        )
    };
}

const RESOLVABLE_REPLIES_SQL: &str = "SELECT pending.reply_message_id
    FROM reply_pair_pending pending
    CROSS JOIN messages reply ON reply.id = pending.reply_message_id
    WHERE reply.in_reply_to_norm IS NOT NULL
      AND reply.direction IN ('inbound', 'outbound')
      AND EXISTS (
          SELECT 1 FROM messages parent
          WHERE parent.account_id = reply.account_id
            AND parent.message_id_header_norm = reply.in_reply_to_norm
            AND parent.id != reply.id
      )";

const PAIR_BACKFILL_SQL: &str = pair_from_stored_reply_sql!("");
pub(crate) const PAIR_FOR_REPLY_SQL: &str = pair_from_stored_reply_sql!(" AND reply.id = ?1");

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use chrono::TimeZone;
    use mxr_core::{Envelope, MessageDirection, MessageFlags, ThreadId};

    async fn store_reply_to_missing_parent(store: &Store) -> Envelope {
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut reply = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::SENT)
            .build();
        reply.provider_id = "reply-to-missing".to_string();
        reply.message_id_header = Some("<reply@example.com>".to_string());
        reply.in_reply_to = Some("<parent@example.com>".to_string());
        reply.date = chrono::Utc.timestamp_opt(1_700_000_200, 0).unwrap();
        store
            .upsert_envelope_with_direction(&reply, MessageDirection::Outbound)
            .await
            .unwrap();
        assert!(!store.try_create_reply_pair(&reply).await.unwrap());
        store.enqueue_reply_pair_pending(&reply).await.unwrap();
        reply
    }

    async fn pending_count(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM reply_pair_pending")
            .fetch_one(store.reader())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn reconcile_starts_with_the_pending_queue_even_without_statistics() {
        let store = Store::in_memory().await.unwrap();
        let query = format!("EXPLAIN QUERY PLAN {}", super::RESOLVABLE_REPLIES_SQL);
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(query))
            .fetch_all(store.reader())
            .await
            .unwrap();
        assert!(plan[0].3.starts_with("SCAN pending"), "{plan:?}");
    }

    #[tokio::test]
    async fn reconcile_leaves_unresolvable_pending_rows_without_taking_the_writer() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("mail.db")).await.unwrap();
        store_reply_to_missing_parent(&store).await;

        let held_writer = store.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
        let migrated = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            store.reconcile_reply_pair_pending(),
        )
        .await
        .expect("an idle reconcile must not wait for the writer")
        .unwrap();
        held_writer.rollback().await.unwrap();

        assert_eq!(migrated, 0);
        assert_eq!(pending_count(&store).await, 1);
    }

    #[tokio::test]
    async fn reconcile_links_a_pending_reply_once_its_parent_is_stored() {
        let store = Store::in_memory().await.unwrap();
        let reply = store_reply_to_missing_parent(&store).await;

        let mut parent = TestEnvelopeBuilder::new()
            .account_id(reply.account_id.clone())
            .build();
        parent.provider_id = "late-parent".to_string();
        parent.message_id_header = Some("<parent@example.com>".to_string());
        parent.date = chrono::Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        store
            .upsert_envelope_with_direction(&parent, MessageDirection::Inbound)
            .await
            .unwrap();

        assert_eq!(store.reconcile_reply_pair_pending().await.unwrap(), 1);
        assert_eq!(pending_count(&store).await, 0);
        let linked_parent: String = sqlx::query_scalar(
            "SELECT parent_message_id FROM reply_pairs WHERE reply_message_id = ?",
        )
        .bind(reply.id.as_str())
        .fetch_one(store.reader())
        .await
        .unwrap();
        assert_eq!(linked_parent, parent.id.as_str());
        assert_eq!(store.reconcile_reply_pair_pending().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn answered_sync_respects_explicit_in_reply_to_skips_drafts_and_enqueues_reindex() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let thread_id = ThreadId::new();

        let mut ancestor = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        ancestor.provider_id = "gmail-ancestor".to_string();
        ancestor.thread_id = thread_id.clone();
        ancestor.message_id_header = Some("<ancestor@example.com>".to_string());
        ancestor.date = chrono::Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        store
            .upsert_envelope_with_direction(&ancestor, MessageDirection::Inbound)
            .await
            .unwrap();

        let mut reply_to_missing = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::SENT)
            .build();
        reply_to_missing.provider_id = "gmail-reply-missing".to_string();
        reply_to_missing.thread_id = thread_id.clone();
        reply_to_missing.message_id_header = Some("<reply-missing@example.com>".to_string());
        reply_to_missing.in_reply_to = Some("<not-synced-yet@example.com>".to_string());
        reply_to_missing.date = chrono::Utc.timestamp_opt(1_700_000_200, 0).unwrap();
        reply_to_missing.references = vec!["<ancestor@example.com>".to_string()];
        store
            .upsert_envelope_with_direction(&reply_to_missing, MessageDirection::Outbound)
            .await
            .unwrap();

        let answered = store
            .sync_answered_flags_for_batch(
                &account.id,
                std::slice::from_ref(&reply_to_missing),
                true,
            )
            .await
            .unwrap();
        assert!(answered.is_empty());
        assert!(!store
            .get_envelope(&ancestor.id)
            .await
            .unwrap()
            .unwrap()
            .flags
            .contains(MessageFlags::ANSWERED));

        let mut draft_reply = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::DRAFT | MessageFlags::SENT)
            .build();
        draft_reply.provider_id = "gmail-draft".to_string();
        draft_reply.thread_id = thread_id.clone();
        draft_reply.message_id_header = Some("<draft-reply@example.com>".to_string());
        draft_reply.in_reply_to = Some("<ancestor@example.com>".to_string());
        draft_reply.date = chrono::Utc.timestamp_opt(1_700_000_250, 0).unwrap();
        store
            .upsert_envelope_with_direction(&draft_reply, MessageDirection::Outbound)
            .await
            .unwrap();
        let _ = store.try_create_reply_pair(&draft_reply).await.unwrap();
        assert!(!store
            .get_envelope(&ancestor.id)
            .await
            .unwrap()
            .unwrap()
            .flags
            .contains(MessageFlags::ANSWERED));

        let mut real_reply = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::SENT)
            .build();
        real_reply.provider_id = "gmail-real-reply".to_string();
        real_reply.thread_id = thread_id;
        real_reply.message_id_header = Some("<real-reply@example.com>".to_string());
        real_reply.in_reply_to = Some("<ancestor@example.com>".to_string());
        real_reply.date = chrono::Utc.timestamp_opt(1_700_000_300, 0).unwrap();
        store
            .upsert_envelope_with_direction(&real_reply, MessageDirection::Outbound)
            .await
            .unwrap();

        let answered_real = store
            .sync_answered_flags_for_batch(&account.id, std::slice::from_ref(&real_reply), true)
            .await
            .unwrap();
        assert_eq!(answered_real, vec![ancestor.id.clone()]);
        assert!(store
            .get_envelope(&ancestor.id)
            .await
            .unwrap()
            .unwrap()
            .flags
            .contains(MessageFlags::ANSWERED));
        let pending_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM search_reindex_pending WHERE message_id = ?")
                .bind(ancestor.id.as_str())
                .fetch_one(store.reader())
                .await
                .unwrap();
        assert_eq!(pending_count, 1);

        let mut ref_only_reply = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::SENT)
            .build();
        ref_only_reply.provider_id = "gmail-ref-only-reply".to_string();
        ref_only_reply.thread_id = ThreadId::new();
        ref_only_reply.message_id_header = Some("<ref-only-reply@example.com>".to_string());
        ref_only_reply.in_reply_to = None;
        ref_only_reply.references = vec!["<late-parent@example.com>".to_string()];
        ref_only_reply.date = chrono::Utc.timestamp_opt(1_700_000_500, 0).unwrap();
        store
            .upsert_envelope_with_direction(&ref_only_reply, MessageDirection::Outbound)
            .await
            .unwrap();

        let mut late_parent = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        late_parent.provider_id = "gmail-late-parent".to_string();
        late_parent.thread_id = ref_only_reply.thread_id.clone();
        late_parent.message_id_header = Some("<late-parent@example.com>".to_string());
        late_parent.date = chrono::Utc.timestamp_opt(1_700_000_400, 0).unwrap();
        store
            .upsert_envelope_with_direction(&late_parent, MessageDirection::Inbound)
            .await
            .unwrap();

        let late_answered = store
            .sync_answered_flags_for_batch(&account.id, std::slice::from_ref(&late_parent), true)
            .await
            .unwrap();
        assert_eq!(late_answered, vec![late_parent.id.clone()]);
        assert!(store
            .get_envelope(&late_parent.id)
            .await
            .unwrap()
            .unwrap()
            .flags
            .contains(MessageFlags::ANSWERED));

        let plan_rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN
             SELECT r.id, r.reference_headers
             FROM messages r
             WHERE r.account_id = ?1
               AND r.in_reply_to_norm IS NULL
               AND r.reference_headers IS NOT NULL
               AND r.reference_headers != '[]'
               AND (r.direction = 'outbound' OR (r.flags & ?2) != 0)
               AND (r.flags & ?3) = 0",
        )
        .bind(account.id.as_str())
        .bind(i64::from(MessageFlags::SENT.bits()))
        .bind(i64::from(MessageFlags::DRAFT.bits()))
        .fetch_all(store.reader())
        .await
        .unwrap();
        assert!(
            plan_rows
                .iter()
                .any(|(_, _, _, detail)| detail.contains("idx_messages_account_references_only")),
            "expected partial index lookup for references-only replies, got {plan_rows:?}"
        );

        let reply_to_plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN
             SELECT 1
             FROM messages r
             WHERE r.account_id = ?1
               AND r.in_reply_to_norm = ?2",
        )
        .bind(account.id.as_str())
        .bind("late-parent@example.com")
        .fetch_all(store.reader())
        .await
        .unwrap();
        assert!(
            reply_to_plan
                .iter()
                .any(|(_, _, _, detail)| detail.contains("idx_messages_account_in_reply_to_norm")),
            "expected partial index lookup for in_reply_to_norm replies, got {reply_to_plan:?}"
        );
    }
}
