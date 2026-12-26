use crate::{decode_id, decode_json, decode_timestamp, encode_json, trace_lookup, trace_query};
use mxr_core::id::*;
use mxr_core::types::*;
use sqlx::Row;
use std::collections::{HashMap, HashSet};

pub(crate) fn future_date_cutoff_timestamp() -> i64 {
    (chrono::Utc::now() + chrono::Duration::days(1)).timestamp()
}

pub(crate) fn clamp_sort_date(date: i64) -> i64 {
    if date > future_date_cutoff_timestamp() {
        0
    } else {
        date
    }
}

impl super::Store {
    /// Upsert an envelope without a direction hint. The `direction` column
    /// stays at its current value on conflict, or defaults to 'unknown' on
    /// insert. Sync paths that know the account's owned addresses should call
    /// `upsert_envelope_with_direction` instead so direction lands correctly
    /// the first time.
    pub async fn upsert_envelope(&self, envelope: &Envelope) -> Result<MessageId, sqlx::Error> {
        self.upsert_envelope_with_direction(envelope, MessageDirection::Unknown)
            .await
    }

    /// Upsert an envelope with an explicit direction.
    ///
    /// On insert, the column is written to `direction.as_db_str()`. On
    /// conflict, the column updates ONLY when the incoming value is a
    /// non-Unknown classification — preserving Slice 8's invariant that a
    /// concrete inbound/outbound classification, once recorded, is sticky.
    /// (Re-syncs that pass `Unknown` shouldn't downgrade a known direction.)
    ///
    /// Returns the id the row actually lives under, which is not always
    /// `envelope.id`: an existing row resolved by the natural key
    /// `(account_id, provider_id)` keeps its own id. Callers that go on to
    /// write dependent rows (body, labels, keywords, search index) must key
    /// them off the returned id.
    pub async fn upsert_envelope_with_direction(
        &self,
        envelope: &Envelope,
        direction: MessageDirection,
    ) -> Result<MessageId, sqlx::Error> {
        // IMMEDIATE because the upsert reads before it writes: a deferred
        // transaction's read pins a WAL snapshot, and the write then fails
        // at once with SQLITE_BUSY / SQLITE_BUSY_SNAPSHOT when another
        // connection holds or has just released the write lock, bypassing
        // `busy_timeout`. Taking the write lock first lets it wait instead.
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let stored = upsert_envelope_tx(&mut tx, envelope, direction).await?;
        tx.commit().await?;
        Ok(stored.id)
    }
}

/// Label replacement against an open connection so a page of synced
/// messages can share one transaction.
pub(crate) async fn replace_message_labels_tx(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
    label_ids: &[LabelId],
    source: EventSource,
) -> Result<(), sqlx::Error> {
    let inbox = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT l.id, m.account_id, EXISTS (
             SELECT 1 FROM message_labels ml WHERE ml.message_id=m.id AND ml.label_id=l.id
         ) FROM messages m JOIN labels l ON l.account_id=m.account_id
         WHERE m.id=? AND l.provider_id='INBOX'",
    )
    .bind(message_id.as_str())
    .fetch_optional(&mut *conn)
    .await?;
    let mid = message_id.as_str();
    sqlx::query!("DELETE FROM message_labels WHERE message_id = ?", mid)
        .execute(&mut *conn)
        .await?;

    for label_id in label_ids {
        let lid = label_id.as_str();
        sqlx::query!(
            "INSERT INTO message_labels (message_id, label_id) VALUES (?, ?)",
            mid,
            lid,
        )
        .execute(&mut *conn)
        .await?;
    }
    if let Some((inbox_id, account, was_inbox)) = inbox {
        let in_inbox = label_ids.iter().any(|id| id.as_str() == inbox_id);
        if in_inbox != was_inbox {
            sqlx::query("INSERT INTO message_events (message_id, account_id, event_type, source, label_id, occurred_at) VALUES (?, ?, ?, ?, ?, ?)")
                .bind(message_id.as_str())
                .bind(account)
                .bind(if in_inbox { "labeled" } else { "archived" })
                .bind(source.as_db_str())
                .bind(inbox_id)
                .bind(chrono::Utc::now().timestamp())
                .execute(&mut *conn).await?;
        }
    }
    Ok(())
}

pub(crate) fn is_inbox_provider_id(provider_id: &str) -> bool {
    provider_id
        .rsplit_once(':')
        .is_some_and(|(mailbox, _)| mailbox.eq_ignore_ascii_case("INBOX"))
}

pub(crate) async fn union_location_labels_tx(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
) -> Result<Vec<LabelId>, sqlx::Error> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT label_ids_json
         FROM message_provider_locations
         WHERE message_id = ?
         ORDER BY updated_at ASC, provider_id ASC",
    )
    .bind(message_id.as_str())
    .fetch_all(&mut *conn)
    .await?;

    let mut merged = Vec::new();
    for raw in rows {
        let parsed: Vec<LabelId> = decode_json(&raw)?;
        for label_id in parsed {
            if !merged.contains(&label_id) {
                merged.push(label_id);
            }
        }
    }
    if merged.is_empty() {
        return Ok(merged);
    }

    let mut existing_ids = HashSet::new();
    for chunk in merged.chunks(crate::SQLITE_BIND_CHUNK) {
        let placeholders: Vec<&str> = chunk.iter().map(|_| "?").collect();
        let sql = format!(
            "SELECT id FROM labels WHERE id IN ({})",
            placeholders.join(", ")
        );
        let mut query = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql));
        for label_id in chunk {
            query = query.bind(label_id.as_str());
        }
        for existing in query.fetch_all(&mut *conn).await? {
            existing_ids.insert(existing);
        }
    }
    merged.retain(|label_id| existing_ids.contains(&label_id.as_str()));
    Ok(merged)
}

pub(crate) async fn record_location_labels_and_replace_tx(
    conn: &mut sqlx::SqliteConnection,
    account_id: &AccountId,
    provider_id: &str,
    message_id: &MessageId,
    label_ids: &[LabelId],
    source: EventSource,
) -> Result<(Vec<LabelId>, usize), sqlx::Error> {
    let encoded_labels = encode_json(&label_ids)?;
    let now = chrono::Utc::now().timestamp();
    sqlx::query(
        "INSERT INTO message_provider_locations
            (account_id, provider_id, message_id, label_ids_json, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(account_id, provider_id) DO UPDATE SET
            message_id = excluded.message_id,
            label_ids_json = excluded.label_ids_json,
            updated_at = excluded.updated_at",
    )
    .bind(account_id.as_str())
    .bind(provider_id)
    .bind(message_id.as_str())
    .bind(&encoded_labels)
    .bind(now)
    .execute(&mut *conn)
    .await?;

    let location_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM message_provider_locations WHERE message_id = ?")
            .bind(message_id.as_str())
            .fetch_one(&mut *conn)
            .await?;

    let effective_label_ids = if location_count <= 1 {
        label_ids.to_vec()
    } else {
        union_location_labels_tx(conn, message_id).await?
    };

    replace_message_labels_tx(conn, message_id, &effective_label_ids, source).await?;
    Ok((effective_label_ids, location_count as usize))
}

pub(crate) async fn sync_location_labels_after_local_mutation_tx(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
    label_ids: &[LabelId],
) -> Result<(), sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT provider_id, label_ids_json
         FROM message_provider_locations
         WHERE message_id = ?
         ORDER BY updated_at DESC, provider_id ASC",
    )
    .bind(message_id.as_str())
    .fetch_all(&mut *conn)
    .await?;

    if rows.is_empty() {
        return Ok(());
    }

    if rows.len() == 1 {
        let encoded = encode_json(&label_ids)?;
        sqlx::query(
            "UPDATE message_provider_locations SET label_ids_json = ? WHERE message_id = ?",
        )
        .bind(&encoded)
        .bind(message_id.as_str())
        .execute(&mut *conn)
        .await?;
        return Ok(());
    }

    let desired: HashSet<&LabelId> = label_ids.iter().collect();
    let primary_provider_id: Option<String> =
        sqlx::query_scalar("SELECT provider_id FROM messages WHERE id = ?")
            .bind(message_id.as_str())
            .fetch_optional(&mut *conn)
            .await?;

    let mut parsed_locations: Vec<(String, Vec<LabelId>)> = Vec::with_capacity(rows.len());
    let mut covered: HashSet<LabelId> = HashSet::new();
    for (provider_id, raw_json) in rows {
        let mut kept = Vec::new();
        if let Ok(ids) = serde_json::from_str::<Vec<LabelId>>(&raw_json) {
            for id in ids {
                if desired.contains(&id) && !kept.contains(&id) {
                    covered.insert(id.clone());
                    kept.push(id);
                }
            }
        }
        parsed_locations.push((provider_id, kept));
    }

    let missing: Vec<LabelId> = label_ids
        .iter()
        .filter(|id| !covered.contains(*id))
        .cloned()
        .collect();
    if !missing.is_empty() {
        let target_idx = primary_provider_id
            .as_deref()
            .and_then(|primary| {
                parsed_locations
                    .iter()
                    .position(|(provider_id, _)| provider_id == primary)
            })
            .unwrap_or(0);
        for id in missing {
            if !parsed_locations[target_idx].1.contains(&id) {
                parsed_locations[target_idx].1.push(id);
            }
        }
    }

    for (provider_id, loc_labels) in parsed_locations {
        let encoded = encode_json(&loc_labels)?;
        sqlx::query(
            "UPDATE message_provider_locations
             SET label_ids_json = ?
             WHERE message_id = ? AND provider_id = ?",
        )
        .bind(&encoded)
        .bind(message_id.as_str())
        .bind(&provider_id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub(crate) async fn message_label_provider_ids_tx(
    conn: &mut sqlx::SqliteConnection,
    message_id: &MessageId,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT labels.provider_id
         FROM message_labels
         JOIN labels ON labels.id = message_labels.label_id
         WHERE message_labels.message_id = ?
         ORDER BY labels.provider_id ASC",
    )
    .bind(message_id.as_str())
    .fetch_all(&mut *conn)
    .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredEnvelope {
    pub(crate) existed: bool,
    pub(crate) id: MessageId,
    pub(crate) provider_id: String,
    pub(crate) thread_id: ThreadId,
    pub(crate) vacated_thread_id: Option<ThreadId>,
}

async fn is_another_message_tx(
    conn: &mut sqlx::SqliteConnection,
    stored_id: &str,
    envelope: &Envelope,
    message_id_header_norm: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let made_from_the_address =
        MessageId::from_scoped_provider_id(&envelope.account_id, "imap", &envelope.provider_id);
    if stored_id == envelope.id.as_str() && envelope.id != made_from_the_address {
        return Ok(false);
    }
    let (stored_norm, date, from_email, subject, size): (Option<String>, i64, String, String, i64) =
        sqlx::query_as(
            "SELECT message_id_header_norm, date, from_email, subject, size_bytes
             FROM messages WHERE id = ?",
        )
        .bind(stored_id)
        .fetch_one(&mut *conn)
        .await?;
    if let (Some(stored), Some(incoming)) = (&stored_norm, message_id_header_norm) {
        return Ok(stored != incoming);
    }
    Ok(date != envelope.date.timestamp()
        || !from_email.eq_ignore_ascii_case(&envelope.from.email)
        || subject != envelope.subject
        || size != envelope.size_bytes as i64)
}

async fn renumbered_message_tx(
    conn: &mut sqlx::SqliteConnection,
    envelope: &Envelope,
    folder_was_renumbered: bool,
) -> Result<Option<(String, String, String)>, sqlx::Error> {
    let Some((mailbox, _)) = envelope.provider_id.rsplit_once(':') else {
        return Ok(None);
    };
    let mut same: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, thread_id, provider_id FROM messages
         WHERE account_id = ? AND date = ? AND +message_id_header_norm IS NULL
           AND from_email = ? COLLATE NOCASE AND subject = ? AND size_bytes = ?
           AND substr(provider_id, 1, length(?) + 1) = ? || ':'
         LIMIT 2",
    )
    .bind(envelope.account_id.as_str())
    .bind(envelope.date.timestamp())
    .bind(&envelope.from.email)
    .bind(&envelope.subject)
    .bind(envelope.size_bytes as i64)
    .bind(mailbox)
    .bind(mailbox)
    .fetch_all(&mut *conn)
    .await?;
    if same.len() != 1 {
        return Ok(None);
    }
    Ok(same.pop().filter(|(_, _, provider_id)| {
        folder_was_renumbered || provider_id.starts_with(&format!("{mailbox}:{NO_ADDRESS}"))
    }))
}

const NO_ADDRESS: &str = "unknown-";

/// Take a provider id away from the message that had it.
///
/// A renumbered IMAP folder gives old UIDs to other messages. The old holder
/// keeps its row and everything attached to it. It gets another copy's id, or
/// one that no server uses until a sync finds the message again.
async fn release_location_tx(
    conn: &mut sqlx::SqliteConnection,
    newcomer: &Envelope,
    holder: &str,
) -> Result<(), sqlx::Error> {
    let account_id = newcomer.account_id.as_str();
    sqlx::query("DELETE FROM message_provider_locations WHERE account_id = ? AND provider_id = ?")
        .bind(&account_id)
        .bind(&newcomer.provider_id)
        .execute(&mut *conn)
        .await?;
    let mailbox = newcomer
        .provider_id
        .rsplit_once(':')
        .map_or(newcomer.provider_id.as_str(), |(mailbox, _)| mailbox);
    sqlx::query(
        "UPDATE messages SET provider_id = COALESCE(
             (SELECT l.provider_id FROM message_provider_locations l
              WHERE l.message_id = messages.id
                AND NOT EXISTS (SELECT 1 FROM messages other
                                WHERE other.account_id = messages.account_id
                                  AND other.provider_id = l.provider_id)
              ORDER BY l.updated_at DESC, l.provider_id LIMIT 1),
             ?)
         WHERE id = ? AND provider_id = ?",
    )
    .bind(format!("{mailbox}:{NO_ADDRESS}{holder}"))
    .bind(holder)
    .bind(&newcomer.provider_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub(crate) struct Place {
    pub(crate) id: MessageId,
    existing: Option<(String, String, String)>,
    matched_via_legacy_bridge: bool,
    record_identity_alias: bool,
}

pub(crate) async fn find_place_tx(
    conn: &mut sqlx::SqliteConnection,
    envelope: &Envelope,
) -> Result<Place, sqlx::Error> {
    let id = envelope.id.as_str();
    let account_id = envelope.account_id.as_str();
    let message_id_header_norm =
        mxr_core::text::normalize_optional_message_id_header(envelope.message_id_header.as_deref());

    let mut existing: Option<(String, String, String)> = sqlx::query_as(
        "SELECT id, thread_id, provider_id FROM messages WHERE account_id = ? AND provider_id = ?",
    )
    .bind(&account_id)
    .bind(&envelope.provider_id)
    .fetch_optional(&mut *conn)
    .await?;

    if existing.is_none() {
        existing = sqlx::query_as(
            "SELECT m.id, m.thread_id, m.provider_id
             FROM message_provider_locations l
             JOIN messages m ON m.id = l.message_id
             WHERE l.account_id = ? AND l.provider_id = ?",
        )
        .bind(&account_id)
        .bind(&envelope.provider_id)
        .fetch_optional(&mut *conn)
        .await?;
    }

    let mut matched_via_legacy_bridge = false;
    let mut record_identity_alias = false;
    let mut colliding_distinct_message = false;
    let mut folder_was_renumbered = false;
    let from_a_folder = envelope.provider_id.contains(':');

    let is_msgid_derived = message_id_header_norm.as_deref().is_some_and(|norm| {
        envelope.id == MessageId::from_scoped_provider_id(&envelope.account_id, "imap:msgid", norm)
    });
    let is_distinct_collision = |cprovider: &str, cfrom: &str, csubject: &str| -> bool {
        is_msgid_derived
            && cprovider != envelope.provider_id
            && cprovider.contains(':')
            && envelope.provider_id.contains(':')
            && (!cfrom.eq_ignore_ascii_case(&envelope.from.email) || csubject != envelope.subject)
    };

    if let Some((holder, _, _)) = &existing {
        if from_a_folder
            && is_another_message_tx(conn, holder, envelope, message_id_header_norm.as_deref())
                .await?
        {
            release_location_tx(conn, envelope, holder).await?;
            existing = None;
            folder_was_renumbered = true;
        }
    }

    if existing.is_none() {
        let by_id: Option<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT id, thread_id, provider_id, from_email, subject
             FROM messages
             WHERE id = ? AND account_id = ?",
        )
        .bind(&id)
        .bind(&account_id)
        .fetch_optional(&mut *conn)
        .await?;

        if let Some((cid, cthread, cprovider, cfrom, csubject)) = by_id {
            if is_distinct_collision(&cprovider, &cfrom, &csubject)
                || (from_a_folder
                    && message_id_header_norm.is_none()
                    && is_another_message_tx(conn, &cid, envelope, None).await?)
            {
                colliding_distinct_message = true;
            } else {
                existing = Some((cid, cthread, cprovider));
            }
        }
    }

    if existing.is_none() && message_id_header_norm.is_none() {
        existing = renumbered_message_tx(conn, envelope, folder_was_renumbered).await?;
    }

    if existing.is_none() && !colliding_distinct_message {
        let by_alias: Option<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT m.id, m.thread_id, m.provider_id, m.from_email, m.subject
             FROM message_identity_aliases a
             JOIN messages m ON m.id = a.message_id
             WHERE a.account_id = ? AND a.alias_id = ?",
        )
        .bind(&account_id)
        .bind(&id)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some((cid, cthread, cprovider, cfrom, csubject)) = by_alias {
            if is_distinct_collision(&cprovider, &cfrom, &csubject) {
                colliding_distinct_message = true;
            } else {
                existing = Some((cid, cthread, cprovider));
                matched_via_legacy_bridge = true;
            }
        }
    }

    if existing.is_none() && !colliding_distinct_message && envelope.provider_id.contains(':') {
        if let Some(norm) = message_id_header_norm.as_deref() {
            let incoming_legacy_id = MessageId::from_scoped_provider_id(
                &envelope.account_id,
                "imap",
                &envelope.provider_id,
            );
            if envelope.id != incoming_legacy_id {
                let candidates: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT id, thread_id, provider_id, from_email, subject
                     FROM messages
                     WHERE account_id = ?
                       AND message_id_header_norm = ?
                       AND instr(provider_id, ':') > 0
                     ORDER BY id ASC",
                )
                .bind(&account_id)
                .bind(norm)
                .fetch_all(&mut *conn)
                .await?;

                let mut matched: Vec<(String, String, String)> = candidates
                    .into_iter()
                    .filter(|(cid, _, cprovider, from_email, subject)| {
                        let legacy_imap_id = MessageId::from_scoped_provider_id(
                            &envelope.account_id,
                            "imap",
                            cprovider,
                        );
                        *cid == legacy_imap_id.as_str()
                            && from_email.eq_ignore_ascii_case(&envelope.from.email)
                            && subject == &envelope.subject
                    })
                    .map(|(cid, cthread, cprovider, _, _)| (cid, cthread, cprovider))
                    .collect();
                if matched.len() == 1 {
                    existing = Some(matched.remove(0));
                    matched_via_legacy_bridge = true;
                    record_identity_alias = true;
                }
            }
        }
    }

    let id = if let Some((stored, _, _)) = &existing {
        decode_stored_id(stored, "id", &account_id, &envelope.provider_id)?
    } else if colliding_distinct_message {
        let fallback =
            MessageId::from_scoped_provider_id(&envelope.account_id, "imap", &envelope.provider_id);
        let fallback_occupied: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?)")
                .bind(fallback.as_str())
                .fetch_one(&mut *conn)
                .await?;
        if fallback_occupied {
            MessageId::new()
        } else {
            fallback
        }
    } else {
        envelope.id.clone()
    };
    Ok(Place {
        id,
        existing,
        matched_via_legacy_bridge,
        record_identity_alias,
    })
}

pub(crate) async fn upsert_envelope_tx(
    conn: &mut sqlx::SqliteConnection,
    envelope: &Envelope,
    direction: MessageDirection,
) -> Result<StoredEnvelope, sqlx::Error> {
    let place = find_place_tx(conn, envelope).await?;
    write_envelope_tx(conn, envelope, direction, place).await
}

pub(crate) async fn write_envelope_tx(
    conn: &mut sqlx::SqliteConnection,
    envelope: &Envelope,
    direction: MessageDirection,
    place: Place,
) -> Result<StoredEnvelope, sqlx::Error> {
    let Place {
        id: stored_id,
        existing,
        matched_via_legacy_bridge,
        record_identity_alias,
    } = place;
    let id = envelope.id.as_str();
    let account_id = envelope.account_id.as_str();
    let thread_id = envelope.thread_id.as_str();
    let from_name = envelope.from.name.as_deref();
    let to_addrs = encode_json(&envelope.to)?;
    let cc_addrs = encode_json(&envelope.cc)?;
    let bcc_addrs = encode_json(&envelope.bcc)?;
    let refs = encode_json(&envelope.references)?;
    let date = envelope.date.timestamp();
    let sort_date = clamp_sort_date(date);
    let message_id_header_norm =
        mxr_core::text::normalize_optional_message_id_header(envelope.message_id_header.as_deref());
    let in_reply_to_norm =
        mxr_core::text::normalize_optional_message_id_header(envelope.in_reply_to.as_deref());
    let flags = envelope.flags.bits() as i64;
    let answered_bit = MessageFlags::ANSWERED.bits() as i64;
    let draft_bit = MessageFlags::DRAFT.bits() as i64;
    let unsub = encode_json(&envelope.unsubscribe)?;
    let has_attachments = envelope.has_attachments;
    let size_bytes = envelope.size_bytes as i64;
    let direction_str = direction.as_db_str();
    let now = chrono::Utc::now().timestamp();

    let link_count = envelope.link_count as i64;
    let body_word_count_persist: Option<i64> = if envelope.body_word_count == 0 {
        None
    } else {
        Some(envelope.body_word_count as i64)
    };

    if let Some((existing_id, existing_thread_id, existing_provider_id)) = existing {
        let next_provider_id = if existing_provider_id == envelope.provider_id {
            existing_provider_id.clone()
        } else if is_inbox_provider_id(&existing_provider_id)
            && !is_inbox_provider_id(&envelope.provider_id)
        {
            let inbox_still_tracked: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1 FROM message_provider_locations
                    WHERE account_id = ? AND provider_id = ? AND message_id = ?
                 )",
            )
            .bind(&account_id)
            .bind(&existing_provider_id)
            .bind(&existing_id)
            .fetch_one(&mut *conn)
            .await?;
            if inbox_still_tracked {
                existing_provider_id.clone()
            } else {
                envelope.provider_id.clone()
            }
        } else {
            envelope.provider_id.clone()
        };

        let updating_primary_copy = next_provider_id == envelope.provider_id;
        let next_thread_id_str =
            if matched_via_legacy_bridge && envelope.thread_id.as_uuid().get_version_num() == 7 {
                existing_thread_id.as_str()
            } else {
                thread_id.as_str()
            };

        sqlx::query(
            "UPDATE messages SET
                provider_id = ?,
                thread_id = ?,
                message_id_header = ?,
                message_id_header_norm = ?,
                in_reply_to = ?,
                in_reply_to_norm = ?,
                reference_headers = ?,
                from_name = ?,
                from_email = ?,
                to_addrs = ?,
                cc_addrs = ?,
                bcc_addrs = ?,
                subject = ?,
                date = ?,
                sort_date = ?,
                flags = CASE
                    WHEN ? = 0 THEN
                        CASE
                            WHEN EXISTS (
                                SELECT 1
                                FROM reply_pairs p
                                JOIN messages r ON r.id = p.reply_message_id
                                WHERE p.parent_message_id = ?
                                  AND p.direction = 'i_replied'
                                  AND (r.flags & ?) = 0
                            ) THEN (flags | ?)
                            ELSE flags
                        END
                    WHEN (flags & ?) != 0 AND NOT EXISTS (
                        SELECT 1 FROM accounts a
                        WHERE a.id = messages.account_id
                          AND LOWER(COALESCE(a.sync_provider, '')) = '\"imap\"'
                    ) THEN (? | ?)
                    WHEN EXISTS (
                        SELECT 1
                        FROM reply_pairs p
                        JOIN messages r ON r.id = p.reply_message_id
                        WHERE p.parent_message_id = ?
                          AND p.direction = 'i_replied'
                          AND (r.flags & ?) = 0
                    ) THEN (? | ?)
                    ELSE ?
                END,
                snippet = ?,
                has_attachments = ?,
                size_bytes = ?,
                unsubscribe_method = ?,
                link_count = ?,
                body_word_count = COALESCE(?, body_word_count),
                direction = CASE
                    WHEN ? = 'unknown' THEN direction
                    ELSE ?
                END
             WHERE id = ?",
        )
        .bind(&next_provider_id)
        .bind(next_thread_id_str)
        .bind(&envelope.message_id_header)
        .bind(&message_id_header_norm)
        .bind(&envelope.in_reply_to)
        .bind(&in_reply_to_norm)
        .bind(&refs)
        .bind(from_name)
        .bind(&envelope.from.email)
        .bind(&to_addrs)
        .bind(&cc_addrs)
        .bind(&bcc_addrs)
        .bind(&envelope.subject)
        .bind(date)
        .bind(sort_date)
        .bind(i64::from(updating_primary_copy))
        .bind(&existing_id)
        .bind(draft_bit)
        .bind(answered_bit)
        .bind(answered_bit)
        .bind(flags)
        .bind(answered_bit)
        .bind(&existing_id)
        .bind(draft_bit)
        .bind(flags)
        .bind(answered_bit)
        .bind(flags)
        .bind(&envelope.snippet)
        .bind(has_attachments)
        .bind(size_bytes)
        .bind(&unsub)
        .bind(link_count)
        .bind(body_word_count_persist)
        .bind(direction_str)
        .bind(direction_str)
        .bind(&existing_id)
        .execute(&mut *conn)
        .await?;

        if record_identity_alias && existing_id != id {
            sqlx::query(
                "INSERT INTO message_identity_aliases (account_id, alias_id, message_id)
                 VALUES (?, ?, ?)
                 ON CONFLICT(account_id, alias_id) DO UPDATE SET
                    message_id = excluded.message_id",
            )
            .bind(&account_id)
            .bind(&id)
            .bind(&existing_id)
            .execute(&mut *conn)
            .await?;
        }

        sqlx::query(
            "INSERT INTO message_provider_locations
                (account_id, provider_id, message_id, label_ids_json, updated_at)
             VALUES (?, ?, ?, '[]', ?)
             ON CONFLICT(account_id, provider_id) DO UPDATE SET
                message_id = excluded.message_id,
                updated_at = excluded.updated_at",
        )
        .bind(&account_id)
        .bind(&envelope.provider_id)
        .bind(&existing_id)
        .bind(now)
        .execute(&mut *conn)
        .await?;

        let previous_thread_id: ThreadId = decode_stored_id(
            &existing_thread_id,
            "thread_id",
            &account_id,
            &envelope.provider_id,
        )?;
        let stored_thread_id = if next_thread_id_str == existing_thread_id {
            previous_thread_id.clone()
        } else {
            envelope.thread_id.clone()
        };
        return Ok(StoredEnvelope {
            existed: true,
            id: stored_id,
            provider_id: next_provider_id,
            thread_id: stored_thread_id.clone(),
            vacated_thread_id: (previous_thread_id != stored_thread_id)
                .then_some(previous_thread_id),
        });
    }

    let insert_id_str = stored_id.as_str();

    sqlx::query(
        "INSERT INTO messages
         (id, account_id, provider_id, thread_id, message_id_header, message_id_header_norm,
          in_reply_to, in_reply_to_norm, reference_headers, from_name, from_email, to_addrs,
          cc_addrs, bcc_addrs, subject, date, sort_date, flags, snippet, has_attachments,
          size_bytes, unsubscribe_method, link_count, body_word_count, direction, stored_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                 CAST(strftime('%s', 'now') AS INTEGER))",
    )
    .bind(&insert_id_str)
    .bind(&account_id)
    .bind(&envelope.provider_id)
    .bind(&thread_id)
    .bind(&envelope.message_id_header)
    .bind(&message_id_header_norm)
    .bind(&envelope.in_reply_to)
    .bind(&in_reply_to_norm)
    .bind(&refs)
    .bind(from_name)
    .bind(&envelope.from.email)
    .bind(&to_addrs)
    .bind(&cc_addrs)
    .bind(&bcc_addrs)
    .bind(&envelope.subject)
    .bind(date)
    .bind(sort_date)
    .bind(flags)
    .bind(&envelope.snippet)
    .bind(has_attachments)
    .bind(size_bytes)
    .bind(&unsub)
    .bind(link_count)
    .bind(body_word_count_persist)
    .bind(direction_str)
    .execute(&mut *conn)
    .await?;

    sqlx::query(
        "INSERT INTO message_provider_locations
            (account_id, provider_id, message_id, label_ids_json, updated_at)
         VALUES (?, ?, ?, '[]', ?)
         ON CONFLICT(account_id, provider_id) DO UPDATE SET
            message_id = excluded.message_id,
            updated_at = excluded.updated_at",
    )
    .bind(&account_id)
    .bind(&envelope.provider_id)
    .bind(&insert_id_str)
    .bind(now)
    .execute(&mut *conn)
    .await?;

    Ok(StoredEnvelope {
        id: stored_id,
        provider_id: envelope.provider_id.clone(),
        thread_id: envelope.thread_id.clone(),
        vacated_thread_id: None,
        existed: false,
    })
}

/// Parse an id read back off a `messages` row, naming the row that broke the
/// invariant. `decode_id` alone reports "invalid uuid" and nothing else, which
/// on the sync hot path says neither which column nor which message is
/// unreadable.
fn decode_stored_id<T>(
    value: &str,
    column: &str,
    account_id: &str,
    provider_id: &str,
) -> Result<T, sqlx::Error>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    decode_id(value).map_err(|error| {
        sqlx::Error::Decode(
            format!(
                "messages.{column} must be a UUID; row under ({account_id}, {provider_id}) has {value:?}: {error}"
            )
            .into(),
        )
    })
}

impl super::Store {
    pub async fn get_envelope(&self, id: &MessageId) -> Result<Option<Envelope>, sqlx::Error> {
        let id_str = id.as_str();
        let started_at = std::time::Instant::now();
        let row = sqlx::query!(
            r#"SELECT
                id as "id!", account_id as "account_id!", provider_id as "provider_id!",
                thread_id as "thread_id!", message_id_header, in_reply_to,
                reference_headers, from_name, from_email as "from_email!",
                to_addrs as "to_addrs!", cc_addrs as "cc_addrs!", bcc_addrs as "bcc_addrs!",
                subject as "subject!", date as "date!", flags as "flags!",
                snippet as "snippet!", has_attachments as "has_attachments!: bool",
                size_bytes as "size_bytes!", unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as "label_provider_ids!: String"
             FROM messages WHERE id = ?"#,
            id_str,
        )
        .fetch_optional(self.reader())
        .await?;
        trace_lookup("message.get_envelope", started_at, row.is_some());

        let envelope = row
            .map(|r| record_to_envelope(envelope_record!(r)))
            .transpose()?;
        let Some(mut envelope) = envelope else {
            return Ok(None);
        };
        let mut envelopes = vec![envelope.clone()];
        self.hydrate_link_metadata(&mut envelopes).await?;
        self.hydrate_envelope_keywords(&mut envelopes).await?;
        envelope = envelopes.remove(0);
        Ok(Some(envelope))
    }

    pub async fn list_envelopes_by_label(
        &self,
        label_id: &LabelId,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let lid = label_id.as_str();
        let lim = limit as i64;
        let off = offset as i64;
        let started_at = std::time::Instant::now();
        let rows = sqlx::query!(
            r#"SELECT
                m.id as "id!", m.account_id as "account_id!", m.provider_id as "provider_id!",
                m.thread_id as "thread_id!", m.message_id_header, m.in_reply_to,
                m.reference_headers, m.from_name, m.from_email as "from_email!",
                m.to_addrs as "to_addrs!", m.cc_addrs as "cc_addrs!", m.bcc_addrs as "bcc_addrs!",
                m.subject as "subject!", m.date as "date!", m.flags as "flags!",
                m.snippet as "snippet!", m.has_attachments as "has_attachments!: bool",
                m.size_bytes as "size_bytes!", m.unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = m.id
                ), '') as "label_provider_ids!: String"
             FROM messages m
             JOIN message_labels ml ON m.id = ml.message_id
             WHERE ml.label_id = ?
             ORDER BY m.sort_date DESC, m.id DESC
             LIMIT ? OFFSET ?"#,
            lid,
            lim,
            off,
        )
        .fetch_all(self.reader())
        .await?;
        trace_query("message.list_envelopes_by_label", started_at, rows.len());

        let mut envelopes: Vec<Envelope> = rows
            .into_iter()
            .map(|r| record_to_envelope(envelope_record!(r)))
            .collect::<Result<Vec<_>, _>>()?;
        self.hydrate_link_metadata(&mut envelopes).await?;
        self.hydrate_envelope_keywords(&mut envelopes).await?;
        Ok(envelopes)
    }

    pub async fn list_envelopes_by_account(
        &self,
        account_id: &AccountId,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let aid = account_id.as_str();
        let lim = limit as i64;
        let off = offset as i64;
        let started_at = std::time::Instant::now();
        let rows = sqlx::query!(
            r#"SELECT
                id as "id!", account_id as "account_id!", provider_id as "provider_id!",
                thread_id as "thread_id!", message_id_header, in_reply_to,
                reference_headers, from_name, from_email as "from_email!",
                to_addrs as "to_addrs!", cc_addrs as "cc_addrs!", bcc_addrs as "bcc_addrs!",
                subject as "subject!", date as "date!", flags as "flags!",
                snippet as "snippet!", has_attachments as "has_attachments!: bool",
                size_bytes as "size_bytes!", unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as "label_provider_ids!: String"
             FROM messages
             WHERE account_id = ?
             ORDER BY sort_date DESC, id DESC
             LIMIT ? OFFSET ?"#,
            aid,
            lim,
            off,
        )
        .fetch_all(self.reader())
        .await?;
        trace_query("message.list_envelopes_by_account", started_at, rows.len());

        let mut envelopes: Vec<Envelope> = rows
            .into_iter()
            .map(|r| record_to_envelope(envelope_record!(r)))
            .collect::<Result<Vec<_>, _>>()?;
        self.hydrate_link_metadata(&mut envelopes).await?;
        self.hydrate_envelope_keywords(&mut envelopes).await?;
        Ok(envelopes)
    }

    pub async fn list_message_ids_by_account(
        &self,
        account_id: &AccountId,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        let aid = account_id.as_str();
        let rows = sqlx::query("SELECT id FROM messages WHERE account_id = ?1")
            .bind(aid)
            .fetch_all(self.reader())
            .await?;

        rows.into_iter()
            .map(|row| decode_id(row.get::<String, _>("id").as_str()))
            .collect()
    }

    /// Message ids with `date >= since`, newest first, across all accounts.
    /// Backs the deliveries backfill scan. Unchecked query (like
    /// `list_message_ids_by_account`) to avoid a `.sqlx` regen for an internal
    /// maintenance query.
    pub async fn list_message_ids_since(
        &self,
        since: chrono::DateTime<chrono::Utc>,
        account_id: Option<&AccountId>,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        let since_ts = since.timestamp();
        let rows = if let Some(account_id) = account_id {
            sqlx::query(
                "SELECT id FROM messages WHERE date >= ?1 AND account_id = ?2 ORDER BY date DESC",
            )
            .bind(since_ts)
            .bind(account_id.as_str())
            .fetch_all(self.reader())
            .await?
        } else {
            sqlx::query("SELECT id FROM messages WHERE date >= ?1 ORDER BY date DESC")
                .bind(since_ts)
                .fetch_all(self.reader())
                .await?
        };
        rows.into_iter()
            .map(|row| decode_id(row.get::<String, _>("id").as_str()))
            .collect()
    }

    pub async fn list_envelopes_by_message_id_header(
        &self,
        account_id: &AccountId,
        message_id_header: &str,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let normalized = mxr_core::text::normalize_message_id_header(message_id_header);
        if normalized.is_empty() {
            return Ok(Vec::new());
        }
        let aid = account_id.as_str();
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(
            r#"SELECT
                id, account_id, provider_id, thread_id, message_id_header, in_reply_to,
                reference_headers, from_name, from_email, to_addrs, cc_addrs, bcc_addrs,
                subject, date, flags, snippet, has_attachments, size_bytes, unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as label_provider_ids
             FROM messages
             WHERE account_id = ? AND message_id_header_norm = ?
             ORDER BY sort_date DESC, id DESC"#,
        )
        .bind(aid)
        .bind(normalized)
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "message.list_envelopes_by_message_id_header",
            started_at,
            rows.len(),
        );

        rows.into_iter()
            .map(|r| sqlite_row_to_envelope(&r))
            .collect()
    }

    pub async fn list_envelopes_by_remote_fingerprint(
        &self,
        account_id: &AccountId,
        subject: &str,
        from_email: &str,
        date: chrono::DateTime<chrono::Utc>,
        size_bytes: u64,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let aid = account_id.as_str();
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(
            r#"SELECT
                id, account_id, provider_id, thread_id, message_id_header, in_reply_to,
                reference_headers, from_name, from_email, to_addrs, cc_addrs, bcc_addrs,
                subject, date, flags, snippet, has_attachments, size_bytes, unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as label_provider_ids
             FROM messages
             WHERE account_id = ?
               AND message_id_header_norm IS NULL
               AND subject = ?
               AND from_email = ?
               AND date = ?
               AND size_bytes = ?
             ORDER BY id DESC"#,
        )
        .bind(aid)
        .bind(subject)
        .bind(from_email)
        .bind(date.timestamp())
        .bind(size_bytes as i64)
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "message.list_envelopes_by_remote_fingerprint",
            started_at,
            rows.len(),
        );

        rows.into_iter()
            .map(|r| sqlite_row_to_envelope(&r))
            .collect()
    }

    pub async fn cached_mail_ids(&self, ids: &[MessageId]) -> Result<HashSet<String>, sqlx::Error> {
        let mut visible = HashSet::with_capacity(ids.len());
        for chunk in ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let sql = format!(
                "SELECT id FROM messages WHERE id IN ({}) AND account_id IN (
                    SELECT id FROM accounts WHERE enabled = 1
                    OR EXISTS (SELECT 1 FROM restore_recovery WHERE singleton = 1)
                )",
                vec!["?"; chunk.len()].join(", ")
            );
            let mut query = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.as_str());
            }
            visible.extend(query.fetch_all(self.reader()).await?);
        }
        Ok(visible)
    }

    pub async fn list_envelopes_by_ids(
        &self,
        message_ids: &[MessageId],
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }

        // Chunked: sync hands this a whole provider page, which can be
        // larger than SQLite's bind-parameter limit.
        let mut by_id = std::collections::HashMap::with_capacity(message_ids.len());
        for chunk in message_ids.chunks(crate::SQLITE_BIND_CHUNK) {
            let placeholders: Vec<String> = chunk.iter().map(|_| "?".to_string()).collect();
            let sql = format!(
                r#"SELECT
                m.id as id, m.account_id as account_id, m.provider_id as provider_id,
                m.thread_id as thread_id, m.message_id_header, m.in_reply_to,
                m.reference_headers, m.from_name, m.from_email as from_email,
                m.to_addrs as to_addrs, m.cc_addrs as cc_addrs, m.bcc_addrs as bcc_addrs,
                m.subject as subject, m.date as date, m.flags as flags,
                m.snippet as snippet, m.has_attachments as has_attachments,
                m.size_bytes as size_bytes, m.unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = m.id
                ), '') as label_provider_ids
             FROM messages m
             WHERE m.id IN ({})"#,
                placeholders.join(", ")
            );

            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            for message_id in chunk {
                query = query.bind(message_id.as_str());
            }

            let started_at = std::time::Instant::now();
            let rows = query.fetch_all(self.reader()).await?;
            trace_query("message.list_envelopes_by_ids", started_at, rows.len());
            for row in rows {
                let envelope = sqlite_row_to_envelope(&row)?;
                by_id.insert(envelope.id.clone(), envelope);
            }
        }

        let mut envelopes: Vec<Envelope> = message_ids
            .iter()
            .filter_map(|message_id| by_id.remove(message_id))
            .collect();
        self.hydrate_link_metadata(&mut envelopes).await?;
        self.hydrate_envelope_keywords(&mut envelopes).await?;
        Ok(envelopes)
    }

    pub async fn list_message_directions_by_ids(
        &self,
        message_ids: &[MessageId],
    ) -> Result<HashMap<MessageId, MessageDirection>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let placeholders: Vec<String> = message_ids.iter().map(|_| "?".to_string()).collect();
        let sql = format!(
            "SELECT id, direction FROM messages WHERE id IN ({})",
            placeholders.join(", ")
        );

        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
        for message_id in message_ids {
            query = query.bind(message_id.as_str());
        }

        let rows = query.fetch_all(self.reader()).await?;
        let mut directions = HashMap::with_capacity(rows.len());
        for row in rows {
            let id = decode_id(row.get::<String, _>("id").as_str())?;
            let direction =
                MessageDirection::from_db_str(row.get::<String, _>("direction").as_str())
                    .unwrap_or(MessageDirection::Unknown);
            directions.insert(id, direction);
        }

        Ok(directions)
    }

    /// Bulk-replace the label set for a message.
    ///
    /// This is the reconciliation path used by sync to mirror remote state;
    /// it does not emit per-label `message_events` rows. Callers that need
    /// per-label attribution must compute the diff and use
    /// `add_message_label` / `remove_message_label`. The inbox transition is
    /// recorded separately, atomically, so full sync and local archive/undo
    /// cannot reuse an older outside-archive signal.
    pub async fn set_message_labels(
        &self,
        message_id: &MessageId,
        label_ids: &[LabelId],
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        replace_message_labels_tx(&mut tx, message_id, label_ids, source).await?;
        sync_location_labels_after_local_mutation_tx(&mut tx, message_id, label_ids).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_location_message_labels(
        &self,
        account_id: &AccountId,
        provider_id: &str,
        message_id: &MessageId,
        label_ids: &[LabelId],
        source: EventSource,
    ) -> Result<(Vec<LabelId>, Vec<String>), sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let (effective, location_count) = record_location_labels_and_replace_tx(
            &mut tx,
            account_id,
            provider_id,
            message_id,
            label_ids,
            source,
        )
        .await?;
        let merged_provider_ids = if location_count > 1 {
            message_label_provider_ids_tx(&mut tx, message_id).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        Ok((effective, merged_provider_ids))
    }

    pub async fn update_message_thread_id(
        &self,
        message_id: &MessageId,
        thread_id: &ThreadId,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE messages SET thread_id = ? WHERE id = ?")
            .bind(thread_id.as_str())
            .bind(message_id.as_str())
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn get_message_id_by_provider_id(
        &self,
        account_id: &AccountId,
        provider_id: &str,
    ) -> Result<Option<MessageId>, sqlx::Error> {
        let aid = account_id.as_str();
        let row = sqlx::query!(
            r#"SELECT id as "id!" FROM messages WHERE account_id = ? AND provider_id = ?"#,
            aid,
            provider_id,
        )
        .fetch_optional(self.reader())
        .await?;

        if let Some(found) = row {
            return Ok(Some(decode_id(&found.id)?));
        }

        let location_row: Option<String> = sqlx::query_scalar(
            "SELECT message_id FROM message_provider_locations WHERE account_id = ? AND provider_id = ?",
        )
        .bind(&aid)
        .bind(provider_id)
        .fetch_optional(self.reader())
        .await?;

        location_row.map(|id| decode_id(&id)).transpose()
    }

    pub async fn thread_ids_by_message_ids(
        &self,
        account_id: &AccountId,
        message_ids: &[MessageId],
    ) -> Result<HashMap<MessageId, ThreadId>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let account_id = account_id.as_str();
        let id_strings: Vec<String> = message_ids.iter().map(MessageId::as_str).collect();
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, thread_id FROM messages
             WHERE account_id = ? AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(&account_id)
        .bind(encode_json(&id_strings)?)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(message_id, thread_id)| {
                let decoded_msg: MessageId = decode_id(&message_id)?;
                let decoded_thread: ThreadId = decode_id(&thread_id)?;
                Ok((decoded_msg, decoded_thread))
            })
            .collect()
    }

    /// The stored thread of each of these provider ids that is already stored.
    /// The stored threads of these messages, found by provider id. A stored
    /// message with a different Message-ID is a different message.
    pub async fn thread_ids_by_provider_id(
        &self,
        account_id: &AccountId,
        messages: &[(&str, Option<&str>)],
    ) -> Result<HashMap<String, ThreadId>, sqlx::Error> {
        let account_id = account_id.as_str();
        let headers: HashMap<&str, Option<String>> = messages
            .iter()
            .map(|(provider_id, header)| {
                let header = mxr_core::text::normalize_optional_message_id_header(*header);
                (*provider_id, header)
            })
            .collect();
        let provider_ids: Vec<&str> = headers.keys().copied().collect();
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT provider_id, thread_id, message_id_header_norm FROM messages
             WHERE account_id = ? AND provider_id IN (SELECT value FROM json_each(?))",
        )
        .bind(&account_id)
        .bind(encode_json(&provider_ids)?)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .filter(|(provider_id, _, stored)| {
                let incoming = headers.get(provider_id.as_str()).and_then(Option::as_ref);
                stored.is_none() || stored.as_ref() == incoming
            })
            .map(|(provider_id, thread_id, _)| {
                let thread_id =
                    decode_stored_id(&thread_id, "thread_id", &account_id, &provider_id)?;
                Ok((provider_id, thread_id))
            })
            .collect()
    }

    pub async fn count_messages_by_account(
        &self,
        account_id: &AccountId,
    ) -> Result<u32, sqlx::Error> {
        let aid = account_id.as_str();
        let row = sqlx::query!(
            r#"SELECT COUNT(*) as "cnt!: i64" FROM messages WHERE account_id = ?"#,
            aid,
        )
        .fetch_one(self.reader())
        .await?;

        Ok(row.cnt as u32)
    }

    pub async fn count_messages_grouped_by_account(
        &self,
    ) -> Result<HashMap<AccountId, u32>, sqlx::Error> {
        let rows = sqlx::query(
            r#"
            SELECT account_id, COUNT(*) as cnt
            FROM messages
            GROUP BY account_id
            "#,
        )
        .fetch_all(self.reader())
        .await?;

        rows.into_iter()
            .map(|row| {
                let account_id: String = row.get("account_id");
                let count: i64 = row.get("cnt");
                Ok((decode_id(&account_id)?, count as u32))
            })
            .collect()
    }

    /// List all envelopes across all accounts, paginated. Used for reindexing.
    pub async fn list_all_envelopes_paginated(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let lim = limit as i64;
        let off = offset as i64;
        let rows = sqlx::query!(
            r#"SELECT
                id as "id!", account_id as "account_id!", provider_id as "provider_id!",
                thread_id as "thread_id!", message_id_header, in_reply_to,
                reference_headers, from_name, from_email as "from_email!",
                to_addrs as "to_addrs!", cc_addrs as "cc_addrs!", bcc_addrs as "bcc_addrs!",
                subject as "subject!", date as "date!", flags as "flags!",
                snippet as "snippet!", has_attachments as "has_attachments!: bool",
                size_bytes as "size_bytes!", unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as "label_provider_ids!: String"
             FROM messages
             ORDER BY sort_date DESC, id DESC
             LIMIT ? OFFSET ?"#,
            lim,
            off,
        )
        .fetch_all(self.reader())
        .await?;

        rows.into_iter()
            .map(|r| record_to_envelope(envelope_record!(r)))
            .collect()
    }

    /// Keyset page of every envelope, ordered by id. Used for full-table scans
    /// (lexical reindex, link-count recompute). Each page is one index seek on
    /// the primary key, so a full scan costs linear time. `after_id` is the
    /// last id of the previous page; `None` starts at the beginning.
    ///
    /// Unchecked query (like `list_envelopes_by_message_id_header`) to avoid a
    /// `.sqlx` regen for an internal maintenance query.
    pub async fn list_envelopes_for_reindex(
        &self,
        after_id: Option<&MessageId>,
        limit: u32,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        let select = "SELECT
                id, account_id, provider_id, thread_id, message_id_header, in_reply_to,
                reference_headers, from_name, from_email, to_addrs, cc_addrs, bcc_addrs,
                subject, date, flags, snippet, has_attachments, size_bytes, unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = messages.id
                ), '') as label_provider_ids
             FROM messages";
        let lim = limit as i64;
        let rows = match after_id {
            Some(after) => {
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "{select} WHERE id > ? ORDER BY id LIMIT ?"
                )))
                .bind(after.as_str())
                .bind(lim)
                .fetch_all(self.reader())
                .await?
            }
            None => {
                sqlx::query(sqlx::AssertSqlSafe(format!("{select} ORDER BY id LIMIT ?")))
                    .bind(lim)
                    .fetch_all(self.reader())
                    .await?
            }
        };

        rows.iter().map(sqlite_row_to_envelope).collect()
    }

    /// Count all messages across all accounts. Used for reindexing.
    pub async fn count_all_messages(&self) -> Result<u32, sqlx::Error> {
        let row = sqlx::query!(r#"SELECT COUNT(*) as "cnt!: i64" FROM messages"#)
            .fetch_one(self.reader())
            .await?;
        Ok(row.cnt as u32)
    }

    /// Bulk-overwrite all flags. The high-level setters (`set_read`,
    /// `set_starred`, `move_to_trash`) are preferred — they emit typed
    /// `message_events` rows. This method intentionally does not emit
    /// events: callers that need attribution should compute the diff and
    /// route through the specific setters.
    pub async fn update_flags(
        &self,
        message_id: &MessageId,
        flags: MessageFlags,
        _source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let flags_val = flags.bits() as i64;
        sqlx::query!("UPDATE messages SET flags = ? WHERE id = ?", flags_val, mid)
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// Set the read flag on a message.
    ///
    /// Detects the (was X) -> (is Y) transition. When Y differs from X the row
    /// is updated, the unread count of its labels follows, AND a
    /// `message_events` row is appended attributing the change to `source`. No-op repeats are silent (no UPDATE, no event).
    pub async fn set_read(
        &self,
        message_id: &MessageId,
        read: bool,
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let row = sqlx::query!(
            r#"SELECT account_id as "account_id!", flags as "flags!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;

        let Some(r) = row else { return Ok(()) };
        let flags = MessageFlags::from_bits_truncate(r.flags as u32);
        if flags.contains(MessageFlags::READ) == read {
            return Ok(());
        }

        let mut tx = self.writer().begin().await?;
        let changed = sqlx::query(
            "UPDATE messages SET flags = flags + ?1 WHERE id = ?2 AND (flags & 1) <> (?1 > 0)",
        )
        .bind(if read { 1_i64 } else { -1 })
        .bind(&mid)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            return Ok(());
        }
        sqlx::query(
            "UPDATE labels SET unread_count = MAX(0, unread_count - ?1)
             WHERE id IN (SELECT label_id FROM message_labels WHERE message_id = ?2)",
        )
        .bind(if read { 1_i64 } else { -1 })
        .bind(&mid)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        let event = MessageEvent {
            message_id: message_id.clone(),
            account_id: crate::decode_id(&r.account_id)?,
            event_type: if read {
                MessageEventType::Read
            } else {
                MessageEventType::Unread
            },
            source,
            label_id: None,
            occurred_at: chrono::Utc::now().timestamp(),
            metadata_json: None,
        };
        self.insert_message_event(&event).await?;
        Ok(())
    }

    /// Set the starred flag on a message.
    ///
    /// Emits `Starred` / `Unstarred` to `message_events` on actual transition
    /// only; no-op repeats are silent.
    pub async fn set_starred(
        &self,
        message_id: &MessageId,
        starred: bool,
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let row = sqlx::query!(
            r#"SELECT account_id as "account_id!", flags as "flags!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;

        let Some(r) = row else { return Ok(()) };
        let mut flags = MessageFlags::from_bits_truncate(r.flags as u32);
        let was_starred = flags.contains(MessageFlags::STARRED);
        if was_starred == starred {
            return Ok(());
        }

        if starred {
            flags.insert(MessageFlags::STARRED);
        } else {
            flags.remove(MessageFlags::STARRED);
        }
        let flags_val = flags.bits() as i64;
        sqlx::query!("UPDATE messages SET flags = ? WHERE id = ?", flags_val, mid)
            .execute(self.writer())
            .await?;

        let event = MessageEvent {
            message_id: message_id.clone(),
            account_id: crate::decode_id(&r.account_id)?,
            event_type: if starred {
                MessageEventType::Starred
            } else {
                MessageEventType::Unstarred
            },
            source,
            label_id: None,
            occurred_at: chrono::Utc::now().timestamp(),
            metadata_json: None,
        };
        self.insert_message_event(&event).await?;
        Ok(())
    }

    /// Get the provider_id for a message.
    pub async fn get_provider_id(
        &self,
        message_id: &MessageId,
    ) -> Result<Option<String>, sqlx::Error> {
        let mid = message_id.as_str();
        let row = sqlx::query!(
            r#"SELECT provider_id as "provider_id!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|r| r.provider_id))
    }

    pub async fn has_non_draft_sent_reply(
        &self,
        message_id: &MessageId,
    ) -> Result<bool, sqlx::Error> {
        let mid = message_id.as_str();
        let draft_bit = i64::from(MessageFlags::DRAFT.bits());
        let exists: i64 = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1
                 FROM reply_pairs p
                 JOIN messages r ON r.id = p.reply_message_id
                 WHERE p.parent_message_id = ?
                   AND p.direction = 'i_replied'
                   AND (r.flags & ?) = 0
             )",
        )
        .bind(&mid)
        .bind(draft_bit)
        .fetch_one(self.reader())
        .await?;
        Ok(exists != 0)
    }

    /// Get the label IDs for a message.
    pub async fn get_message_label_ids(
        &self,
        message_id: &MessageId,
    ) -> Result<Vec<LabelId>, sqlx::Error> {
        let mid = message_id.as_str();
        let rows = sqlx::query!(
            r#"SELECT label_id as "label_id!" FROM message_labels WHERE message_id = ?"#,
            mid,
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| decode_id(&r.label_id)).collect()
    }

    /// Add a label to a message.
    ///
    /// Idempotent — duplicate adds are silent (no `Labeled` event emitted).
    pub async fn list_message_provider_ids(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
    ) -> Result<Vec<String>, sqlx::Error> {
        let aid = account_id.as_str();
        let mid = message_id.as_str();
        let mut provider_ids: Vec<String> = sqlx::query_scalar(
            "SELECT provider_id
             FROM message_provider_locations
             WHERE account_id = ? AND message_id = ?
             ORDER BY updated_at DESC, provider_id ASC",
        )
        .bind(&aid)
        .bind(&mid)
        .fetch_all(self.reader())
        .await?;

        if let Some(primary) = sqlx::query_scalar::<_, String>(
            "SELECT provider_id FROM messages WHERE account_id = ? AND id = ?",
        )
        .bind(&aid)
        .bind(&mid)
        .fetch_optional(self.reader())
        .await?
        {
            if !provider_ids.contains(&primary) {
                provider_ids.push(primary);
            }
        }
        Ok(provider_ids)
    }

    pub async fn add_message_label(
        &self,
        message_id: &MessageId,
        label_id: &LabelId,
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let lid = label_id.as_str();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let result = sqlx::query!(
            "INSERT OR IGNORE INTO message_labels (message_id, label_id) VALUES (?, ?)",
            mid,
            lid,
        )
        .execute(&mut *tx)
        .await?;

        if result.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(());
        }

        let current_label_ids: Vec<LabelId> = sqlx::query_scalar::<_, String>(
            "SELECT label_id FROM message_labels WHERE message_id = ?",
        )
        .bind(&mid)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|raw| crate::decode_id(&raw))
        .collect::<Result<Vec<_>, _>>()?;
        sync_location_labels_after_local_mutation_tx(&mut tx, message_id, &current_label_ids)
            .await?;
        tx.commit().await?;

        let account_row = sqlx::query!(
            r#"SELECT account_id as "account_id!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;
        let Some(ar) = account_row else { return Ok(()) };

        let event = MessageEvent {
            message_id: message_id.clone(),
            account_id: crate::decode_id(&ar.account_id)?,
            event_type: MessageEventType::Labeled,
            source,
            label_id: Some(label_id.clone()),
            occurred_at: chrono::Utc::now().timestamp(),
            metadata_json: None,
        };
        self.insert_message_event(&event).await?;
        Ok(())
    }

    pub async fn remove_message_label(
        &self,
        message_id: &MessageId,
        label_id: &LabelId,
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let lid = label_id.as_str();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let result = sqlx::query!(
            "DELETE FROM message_labels WHERE message_id = ? AND label_id = ?",
            mid,
            lid,
        )
        .execute(&mut *tx)
        .await?;

        if result.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(());
        }

        let current_label_ids: Vec<LabelId> = sqlx::query_scalar::<_, String>(
            "SELECT label_id FROM message_labels WHERE message_id = ?",
        )
        .bind(&mid)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|raw| crate::decode_id(&raw))
        .collect::<Result<Vec<_>, _>>()?;
        sync_location_labels_after_local_mutation_tx(&mut tx, message_id, &current_label_ids)
            .await?;
        tx.commit().await?;

        let account_row = sqlx::query!(
            r#"SELECT account_id as "account_id!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;
        let Some(ar) = account_row else { return Ok(()) };

        let event = MessageEvent {
            message_id: message_id.clone(),
            account_id: crate::decode_id(&ar.account_id)?,
            event_type: MessageEventType::Unlabeled,
            source,
            label_id: Some(label_id.clone()),
            occurred_at: chrono::Utc::now().timestamp(),
            metadata_json: None,
        };
        self.insert_message_event(&event).await?;
        Ok(())
    }

    /// Count total rows in the message_labels junction table.
    pub async fn count_message_labels(&self) -> Result<u32, sqlx::Error> {
        let row = sqlx::query!(r#"SELECT COUNT(*) as "cnt!: i64" FROM message_labels"#,)
            .fetch_one(self.reader())
            .await?;
        Ok(row.cnt as u32)
    }

    /// Whether any message in one account has a label association.
    pub async fn account_has_message_labels(
        &self,
        account_id: &AccountId,
    ) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM message_labels ml
             JOIN messages m ON m.id = ml.message_id
             WHERE m.account_id = ?)",
        )
        .bind(account_id.as_str())
        .fetch_one(self.reader())
        .await
    }

    /// Mark a message as trashed (update flags).
    ///
    /// Emits `Trashed` to `message_events` only when the TRASH bit was clear;
    /// re-trashing an already-trashed message is silent.
    pub async fn move_to_trash(
        &self,
        message_id: &MessageId,
        source: EventSource,
    ) -> Result<(), sqlx::Error> {
        let mid = message_id.as_str();
        let row = sqlx::query!(
            r#"SELECT account_id as "account_id!", flags as "flags!" FROM messages WHERE id = ?"#,
            mid,
        )
        .fetch_optional(self.reader())
        .await?;

        let Some(r) = row else { return Ok(()) };
        let mut flags = MessageFlags::from_bits_truncate(r.flags as u32);
        if flags.contains(MessageFlags::TRASH) {
            return Ok(());
        }

        flags.insert(MessageFlags::TRASH);
        let flags_val = flags.bits() as i64;
        sqlx::query!("UPDATE messages SET flags = ? WHERE id = ?", flags_val, mid)
            .execute(self.writer())
            .await?;

        let event = MessageEvent {
            message_id: message_id.clone(),
            account_id: crate::decode_id(&r.account_id)?,
            event_type: MessageEventType::Trashed,
            source,
            label_id: None,
            occurred_at: chrono::Utc::now().timestamp(),
            metadata_json: None,
        };
        self.insert_message_event(&event).await?;
        Ok(())
    }

    /// Get distinct contacts (name + email) from message senders, ordered by frequency.
    pub async fn list_contacts(&self, limit: u32) -> Result<Vec<(String, String)>, sqlx::Error> {
        let lim = limit as i64;
        let rows = sqlx::query_as::<_, (String, String)>(
            r#"SELECT
                COALESCE(from_name, '') as name,
                from_email as email
             FROM messages
             WHERE from_email != ''
             GROUP BY from_email
             ORDER BY COUNT(*) DESC
             LIMIT ?"#,
        )
        .bind(lim)
        .fetch_all(self.reader())
        .await?;
        Ok(rows)
    }

    pub async fn list_subscriptions(
        &self,
        account_id: Option<&AccountId>,
        limit: u32,
    ) -> Result<Vec<SubscriptionSummary>, sqlx::Error> {
        let none_unsubscribe = encode_json(&UnsubscribeMethod::None)?;
        let trash_flag = MessageFlags::TRASH.bits() as i64;
        let spam_flag = MessageFlags::SPAM.bits() as i64;
        let read_flag = MessageFlags::READ.bits() as i64;
        let archived_flag = MessageFlags::ARCHIVED.bits() as i64;
        let lim = limit as i64;
        let account_id_str = account_id.map(std::string::ToString::to_string);

        let rows = sqlx::query(
            r#"WITH ranked AS (
                SELECT
                    id,
                    account_id,
                    provider_id,
                    thread_id,
                    from_name,
                    from_email,
                    subject,
                    snippet,
                    date,
                    sort_date,
                    flags,
                    has_attachments,
                    size_bytes,
                    unsubscribe_method,
                    COUNT(*) OVER (
                        PARTITION BY account_id, LOWER(from_email)
                    ) AS message_count,
                    SUM(CASE WHEN (flags & ?) = ? OR EXISTS (
                            SELECT 1 FROM reading_state rs
                            WHERE rs.message_id = messages.id AND rs.opened_at IS NOT NULL
                        ) THEN 1 ELSE 0 END) OVER (
                        PARTITION BY account_id, LOWER(from_email)
                    ) AS opened_count,
                    SUM(CASE
                            WHEN (flags & ?) = ? AND (flags & ?) = 0 THEN 1
                            ELSE 0
                        END) OVER (
                        PARTITION BY account_id, LOWER(from_email)
                    ) AS archived_unread_count,
                    ROW_NUMBER() OVER (
                        PARTITION BY account_id, LOWER(from_email)
                        ORDER BY sort_date DESC, id DESC
                    ) AS rn
                FROM messages
                WHERE from_email != ''
                  AND unsubscribe_method IS NOT NULL
                  AND unsubscribe_method != ?
                  AND (flags & ?) = 0
                  AND (flags & ?) = 0
                  AND (? IS NULL OR account_id = ?)
            )
            SELECT
                id,
                account_id,
                provider_id,
                thread_id,
                from_name,
                from_email,
                subject,
                snippet,
                date,
                flags,
                has_attachments,
                size_bytes,
                unsubscribe_method,
                message_count,
                opened_count,
                archived_unread_count
            FROM ranked
            WHERE rn = 1
            ORDER BY sort_date DESC, id DESC
            LIMIT ?"#,
        )
        .bind(read_flag)
        .bind(read_flag)
        .bind(archived_flag)
        .bind(archived_flag)
        .bind(read_flag)
        .bind(none_unsubscribe)
        .bind(trash_flag)
        .bind(spam_flag)
        .bind(&account_id_str)
        .bind(&account_id_str)
        .bind(lim)
        .fetch_all(self.reader())
        .await?;

        rows.into_iter()
            .map(|row| {
                Ok(SubscriptionSummary {
                    account_id: decode_id(&row.get::<String, _>("account_id"))?,
                    sender_name: row.get::<Option<String>, _>("from_name"),
                    sender_email: row.get::<String, _>("from_email"),
                    message_count: row.get::<i64, _>("message_count") as u32,
                    latest_message_id: decode_id(&row.get::<String, _>("id"))?,
                    latest_provider_id: row.get::<String, _>("provider_id"),
                    latest_thread_id: decode_id(&row.get::<String, _>("thread_id"))?,
                    latest_subject: row.get::<String, _>("subject"),
                    latest_snippet: row.get::<String, _>("snippet"),
                    latest_date: decode_timestamp(row.get::<i64, _>("date"))?,
                    latest_flags: MessageFlags::from_bits_truncate(
                        row.get::<i64, _>("flags") as u32
                    ),
                    latest_has_attachments: row.get::<bool, _>("has_attachments"),
                    latest_size_bytes: row.get::<i64, _>("size_bytes") as u64,
                    unsubscribe: row
                        .get::<Option<String>, _>("unsubscribe_method")
                        .as_deref()
                        .map(decode_json::<UnsubscribeMethod>)
                        .transpose()?
                        .unwrap_or(UnsubscribeMethod::None),
                    opened_count: row.get::<i64, _>("opened_count") as u32,
                    replied_count: 0,
                    archived_unread_count: row.get::<i64, _>("archived_unread_count") as u32,
                })
            })
            .collect()
    }

    /// Update the link-metrics columns for a single message. Used by the
    /// `mxr doctor --recompute-link-counts` backfill. `body_word_count` is
    /// always written here (the backfill knows the body content); the sync
    /// upsert path preserves the prior value when given zero.
    pub async fn update_link_metrics(
        &self,
        message_id: &MessageId,
        link_count: u32,
        body_word_count: u32,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE messages SET link_count = ?, body_word_count = ? WHERE id = ?")
            .bind(link_count as i64)
            .bind(body_word_count as i64)
            .bind(message_id.as_str())
            .execute(self.writer())
            .await?;
        Ok(())
    }

    /// Bulk-hydrate `link_count` and `body_word_count` onto envelopes that were
    /// read via the existing offline-cached `query!` macros (which don't yet
    /// select these columns). Single round-trip per call. Safe no-op when the
    /// input is empty.
    pub async fn hydrate_link_metadata(
        &self,
        envelopes: &mut [Envelope],
    ) -> Result<(), sqlx::Error> {
        if envelopes.is_empty() {
            return Ok(());
        }
        // Chunked for the same reason the envelope query is: callers hand
        // this a whole sync page, which can exceed SQLite's bind limit.
        let mut by_id: std::collections::HashMap<String, (i64, i64)> =
            std::collections::HashMap::with_capacity(envelopes.len());
        for chunk in envelopes.chunks(crate::SQLITE_BIND_CHUNK) {
            let placeholders: Vec<&str> = chunk.iter().map(|_| "?").collect();
            let sql = format!(
                "SELECT id, link_count, COALESCE(body_word_count, 0) AS body_word_count \
                 FROM messages WHERE id IN ({})",
                placeholders.join(",")
            );
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            for envelope in chunk {
                query = query.bind(envelope.id.as_str());
            }
            for row in query.fetch_all(self.reader()).await? {
                use sqlx::Row;
                let id: String = row.try_get("id").unwrap_or_default();
                let link_count: i64 = row.try_get("link_count").unwrap_or(0);
                let body_word_count: i64 = row.try_get("body_word_count").unwrap_or(0);
                by_id.insert(id, (link_count, body_word_count));
            }
        }
        for envelope in envelopes {
            if let Some((link_count, body_word_count)) = by_id.remove(&envelope.id.as_str()) {
                envelope.link_count = link_count.max(0) as u32;
                envelope.body_word_count = body_word_count.max(0) as u32;
            }
        }
        Ok(())
    }
}

/// Shared helper to convert individual field values into an Envelope.
/// Used by both message.rs and thread.rs queries since the `query!` macro
/// returns different anonymous types for each call site.
pub(crate) struct EnvelopeRecord<'a> {
    pub id: &'a str,
    pub account_id: &'a str,
    pub provider_id: &'a str,
    pub thread_id: &'a str,
    pub message_id_header: Option<&'a str>,
    pub in_reply_to: Option<&'a str>,
    pub reference_headers: Option<&'a str>,
    pub from_name: Option<&'a str>,
    pub from_email: &'a str,
    pub to_addrs: &'a str,
    pub cc_addrs: &'a str,
    pub bcc_addrs: &'a str,
    pub subject: &'a str,
    pub date: i64,
    pub flags: i64,
    pub snippet: &'a str,
    pub has_attachments: bool,
    pub size_bytes: i64,
    pub unsubscribe_method: Option<&'a str>,
    pub label_provider_ids: &'a str,
}

macro_rules! envelope_record {
    ($row:expr) => {
        $crate::message::EnvelopeRecord {
            id: &$row.id,
            account_id: &$row.account_id,
            provider_id: &$row.provider_id,
            thread_id: &$row.thread_id,
            message_id_header: $row.message_id_header.as_deref(),
            in_reply_to: $row.in_reply_to.as_deref(),
            reference_headers: $row.reference_headers.as_deref(),
            from_name: $row.from_name.as_deref(),
            from_email: &$row.from_email,
            to_addrs: &$row.to_addrs,
            cc_addrs: &$row.cc_addrs,
            bcc_addrs: &$row.bcc_addrs,
            subject: &$row.subject,
            date: $row.date,
            flags: $row.flags,
            snippet: &$row.snippet,
            has_attachments: $row.has_attachments,
            size_bytes: $row.size_bytes,
            unsubscribe_method: $row.unsubscribe_method.as_deref(),
            label_provider_ids: &$row.label_provider_ids,
        }
    };
}

pub(crate) use envelope_record;

pub(crate) fn record_to_envelope(record: EnvelopeRecord<'_>) -> Result<Envelope, sqlx::Error> {
    let EnvelopeRecord {
        id,
        account_id,
        provider_id,
        thread_id,
        message_id_header,
        in_reply_to,
        reference_headers,
        from_name,
        from_email,
        to_addrs,
        cc_addrs,
        bcc_addrs,
        subject,
        date,
        flags,
        snippet,
        has_attachments,
        size_bytes,
        unsubscribe_method,
        label_provider_ids,
    } = record;

    Ok(Envelope {
        id: decode_id(id)?,
        account_id: decode_id(account_id)?,
        provider_id: provider_id.to_string(),
        thread_id: decode_id(thread_id)?,
        message_id_header: message_id_header.map(std::string::ToString::to_string),
        in_reply_to: in_reply_to.map(std::string::ToString::to_string),
        references: reference_headers
            .map(decode_json::<Vec<String>>)
            .transpose()?
            .unwrap_or_default(),
        from: Address {
            name: from_name.map(std::string::ToString::to_string),
            email: from_email.to_string(),
        },
        to: decode_json(to_addrs)?,
        cc: decode_json(cc_addrs)?,
        bcc: decode_json(bcc_addrs)?,
        subject: subject.to_string(),
        date: decode_timestamp(date)?,
        flags: MessageFlags::from_bits_truncate(flags as u32),
        snippet: snippet.to_string(),
        has_attachments,
        size_bytes: size_bytes as u64,
        unsubscribe: unsubscribe_method
            .map(decode_json::<UnsubscribeMethod>)
            .transpose()?
            .unwrap_or(UnsubscribeMethod::None),
        link_count: 0,
        body_word_count: 0,
        label_provider_ids: if label_provider_ids.is_empty() {
            vec![]
        } else {
            label_provider_ids
                .split('\u{1f}')
                .filter(|provider_id| !provider_id.is_empty())
                .map(str::to_string)
                .collect()
        },
        keywords: std::collections::BTreeSet::new(),
    })
}

pub(crate) fn sqlite_row_to_envelope(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<Envelope, sqlx::Error> {
    let id = row.get::<String, _>("id");
    let account_id = row.get::<String, _>("account_id");
    let provider_id = row.get::<String, _>("provider_id");
    let thread_id = row.get::<String, _>("thread_id");
    let message_id_header = row.get::<Option<String>, _>("message_id_header");
    let in_reply_to = row.get::<Option<String>, _>("in_reply_to");
    let reference_headers = row.get::<Option<String>, _>("reference_headers");
    let from_name = row.get::<Option<String>, _>("from_name");
    let from_email = row.get::<String, _>("from_email");
    let to_addrs = row.get::<String, _>("to_addrs");
    let cc_addrs = row.get::<String, _>("cc_addrs");
    let bcc_addrs = row.get::<String, _>("bcc_addrs");
    let subject = row.get::<String, _>("subject");
    let date = row.get::<i64, _>("date");
    let flags = row.get::<i64, _>("flags");
    let snippet = row.get::<String, _>("snippet");
    let has_attachments = row.get::<bool, _>("has_attachments");
    let size_bytes = row.get::<i64, _>("size_bytes");
    let unsubscribe_method = row.get::<Option<String>, _>("unsubscribe_method");
    let label_provider_ids = row.get::<String, _>("label_provider_ids");

    record_to_envelope(EnvelopeRecord {
        id: &id,
        account_id: &account_id,
        provider_id: &provider_id,
        thread_id: &thread_id,
        message_id_header: message_id_header.as_deref(),
        in_reply_to: in_reply_to.as_deref(),
        reference_headers: reference_headers.as_deref(),
        from_name: from_name.as_deref(),
        from_email: &from_email,
        to_addrs: &to_addrs,
        cc_addrs: &cc_addrs,
        bcc_addrs: &bcc_addrs,
        subject: &subject,
        date,
        flags,
        snippet: &snippet,
        has_attachments,
        size_bytes,
        unsubscribe_method: unsubscribe_method.as_deref(),
        label_provider_ids: &label_provider_ids,
    })
}
