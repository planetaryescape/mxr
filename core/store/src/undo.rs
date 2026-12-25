//! Persistence for the mutation-undo log.
//!
//! Each row records the prior state of a batch of envelopes affected by a
//! recent destructive mutation, plus an `expires_at` timestamp. The daemon
//! reads a row when handling `Request::UndoMutation`, applies the reverse
//! op, and deletes the row.

use mxr_core::{AccountId, MessageId};
use serde::{Deserialize, Serialize};
use sqlx::Row;

/// Coarse classification of an undoable mutation, used so the daemon
/// knows what reverse op to issue against the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoableMutationKind {
    Archive,
    Trash,
    Spam,
    SetRead,
    /// Star or unstar: each message's own prior star, from its flags.
    Star,
    ReadAndArchive,
    /// Move and label edits: restoring the prior label set reverses them.
    Labels,
    /// The desk's Done: labels and read state per message, plus the
    /// conversations' dismissals and any promise it resolved (`DeskUndo`).
    DeskDone,
    /// Reply later or "bring it back if no reply" at a time: only the
    /// flags and reminders it replaced (`DeskUndo`), no message changes.
    Deferral,
    /// Done in one mode: that mode's mark or ticked-off to-dos
    /// (`DeskUndo`), plus labels and read state when the last mode let go
    /// and the thread was archived.
    ModeDone,
    /// A newsletter highlight removed or re-noted (`DeskUndo::highlights`);
    /// no message changes.
    Highlight,
}

/// Snapshot of a single envelope's state right before a mutation was
/// applied. The daemon uses this to restore the local store and to
/// derive the reverse provider op.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoEntrySnapshot {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub provider_id: String,
    /// `MessageFlags::bits()` of the prior flags. Stored as a raw integer
    /// so the schema is forward-compatible with future flag additions.
    pub prior_flags_bits: u32,
    /// Provider label IDs the message had before the mutation. Restoring
    /// this set re-attaches the message to the right local labels and
    /// implies what reverse provider mutation to send.
    pub prior_label_provider_ids: Vec<String>,
    /// The mutation failed on this message, possibly after the provider
    /// applied it (the local copy may not show the change). Undo sends the
    /// reverse to the provider whatever the local diff says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uncertain: bool,
    #[serde(default, skip_serializing_if = "changes_no_flag")]
    pub flags_named_as_labels: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub was_going_to_inbox: bool,
    /// The change that still waited for the mail server under this one. Undo
    /// goes back to it, not to the state the server last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<crate::EarlierPush>,
}

const fn changes_no_flag(bits: &u32) -> bool {
    *bits == 0
}

/// What the desk's Done changed beyond messages, as it was before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeskUndo {
    /// Exact promise/task states changed together by Desk Done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promise_resolutions: Vec<crate::PromiseResolution>,
    #[serde(default)]
    pub dismissals: Vec<crate::DeskDismissalPrior>,
    #[serde(default)]
    pub commitments: Vec<CommitmentPrior>,
    /// Messages whose reply-later flag Done cleared, with when each was set.
    /// Written by earlier versions; new entries use `reply_later_priors`.
    #[serde(default)]
    pub reply_later: Vec<(MessageId, chrono::DateTime<chrono::Utc>)>,
    /// Reply-later flags as they were before, time included (`None`: not
    /// flagged).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reply_later_priors: Vec<(MessageId, Option<crate::ReplyLaterState>)>,
    /// "Bring it back if no reply" reminders as they were before (`None`:
    /// there was none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reminder_priors: Vec<(MessageId, Option<crate::ReminderState>)>,
    /// Per-mode done marks as they were before (`mode_done`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mode_done: Vec<crate::ModeDonePrior>,
    /// To-dos a mode's done ticked off, to reopen as they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos_ticked: Vec<TodoTickPrior>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticked_at: Option<i64>,
    /// Newsletter highlights removed, or whose note was edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<HighlightPrior>,
}

/// A newsletter highlight before a removal or note edit, to put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightPrior {
    pub row: crate::ReadingHighlightRow,
    /// Removed (insert it again) rather than edited (restore its note).
    pub removed: bool,
}

/// A to-do before a mode's done ticked it off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoTickPrior {
    pub id: String,
    /// Reopening puts this back, so an undo doesn't make the row the
    /// user's (a user's row never expires).
    pub user_edited: bool,
}

impl DeskUndo {
    pub fn is_empty(&self) -> bool {
        self.promise_resolutions.is_empty()
            && self.dismissals.is_empty()
            && self.commitments.is_empty()
            && self.reply_later.is_empty()
            && self.reply_later_priors.is_empty()
            && self.reminder_priors.is_empty()
            && self.mode_done.is_empty()
            && self.todos_ticked.is_empty()
            && self.highlights.is_empty()
    }
}

/// A promise's status before Done resolved it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitmentPrior {
    pub account_id: AccountId,
    pub id: String,
    pub status: crate::CommitmentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone)]
pub struct UndoEntry {
    pub mutation_id: String,
    pub kind: UndoableMutationKind,
    pub snapshots: Vec<UndoEntrySnapshot>,
    /// Set by the desk's Done; restored along with the snapshots.
    pub desk: Option<DeskUndo>,
    pub applied_at: i64,
    pub expires_at: i64,
}

impl UndoEntry {
    /// Decode one `mutation_undo_log` row, read or claimed.
    fn from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        let kind_value: String = row.try_get("mutation_kind")?;
        let kind: UndoableMutationKind =
            super::decode_json(&format!("\"{}\"", kind_value.replace('"', "")))?;
        let snapshots_json: String = row.try_get("prior_state_json")?;
        let snapshots: Vec<UndoEntrySnapshot> = super::decode_json(&snapshots_json)?;
        let desk = row
            .try_get::<Option<String>, _>("desk_state_json")?
            .map(|json| super::decode_json::<DeskUndo>(&json))
            .transpose()?;
        Ok(Self {
            mutation_id: row.try_get("mutation_id")?,
            kind,
            snapshots,
            desk,
            applied_at: row.try_get("applied_at")?,
            expires_at: row.try_get("expires_at")?,
        })
    }
}

pub(crate) async fn write_undo_entry_on(
    conn: &mut sqlx::SqliteConnection,
    entry: &UndoEntry,
) -> Result<(), sqlx::Error> {
    let snapshots_json = super::encode_json(&entry.snapshots)?;
    let kind_json = super::encode_json(&entry.kind)?;
    let kind_value = kind_json.trim_matches('"').to_string();
    let desk_json = entry.desk.as_ref().map(super::encode_json).transpose()?;
    sqlx::query(
        "INSERT OR REPLACE INTO mutation_undo_log
         (mutation_id, mutation_kind, prior_state_json, desk_state_json, applied_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&entry.mutation_id)
    .bind(kind_value)
    .bind(snapshots_json)
    .bind(desk_json)
    .bind(entry.applied_at)
    .bind(entry.expires_at)
    .execute(conn)
    .await?;
    Ok(())
}

impl super::Store {
    /// Persist a batch undo entry. Idempotent on `mutation_id` — re-inserts
    /// of the same id replace the row (the caller controls id generation
    /// so this is only relevant for retries).
    pub async fn write_undo_entry(&self, entry: &UndoEntry) -> Result<(), sqlx::Error> {
        let mut conn = self.writer().acquire().await?;
        write_undo_entry_on(&mut conn, entry).await
    }

    /// Read an undo entry by id. Returns `Ok(None)` if the id is unknown
    /// (already consumed or never existed). The caller is responsible
    /// for the `expires_at` check.
    pub async fn read_undo_entry(
        &self,
        mutation_id: &str,
    ) -> Result<Option<UndoEntry>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT mutation_id, mutation_kind, prior_state_json, desk_state_json,
                    applied_at, expires_at
             FROM mutation_undo_log
             WHERE mutation_id = ?",
        )
        .bind(mutation_id)
        .fetch_optional(self.reader())
        .await?;
        row.as_ref().map(UndoEntry::from_row).transpose()
    }

    /// Claim an undo entry: read and delete it in one statement, so two
    /// overlapping undos of the same id can't both see it live. Returns
    /// `Ok(None)` when another caller already took it (or it never existed).
    /// A partly failed undo writes what still needs retrying back under the
    /// same id with [`Self::write_undo_entry`].
    pub async fn take_undo_entry(
        &self,
        mutation_id: &str,
    ) -> Result<Option<UndoEntry>, sqlx::Error> {
        let row = sqlx::query(
            "DELETE FROM mutation_undo_log
             WHERE mutation_id = ?1
             RETURNING mutation_id, mutation_kind, prior_state_json,
                       desk_state_json, applied_at, expires_at",
        )
        .bind(mutation_id)
        .fetch_optional(self.writer())
        .await?;
        row.as_ref().map(UndoEntry::from_row).transpose()
    }

    /// Delete an undo entry by id. The undo itself claims with
    /// [`Self::take_undo_entry`]; this serves callers that already hold the
    /// entry, such as recovery cleanup.
    pub async fn delete_undo_entry(&self, mutation_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM mutation_undo_log WHERE mutation_id = ?")
            .bind(mutation_id)
            .execute(self.writer())
            .await?;
        Ok(())
    }

    pub async fn live_undo_ids(
        &self,
        mutation_ids: &[String],
        now: i64,
    ) -> Result<std::collections::HashSet<String>, sqlx::Error> {
        if mutation_ids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT mutation_id FROM mutation_undo_log WHERE expires_at > ",
        );
        query.push_bind(now);
        query.push(" AND mutation_id IN (");
        let mut ids = query.separated(", ");
        for id in mutation_ids {
            ids.push_bind(id);
        }
        ids.push_unseparated(")");
        let live: Vec<String> = query.build_query_scalar().fetch_all(self.reader()).await?;
        Ok(live.into_iter().collect())
    }

    /// Move the expiry of these entries to `expires_at`, never to an earlier
    /// time.
    pub async fn extend_undo_entries(
        &self,
        mutation_ids: &[String],
        expires_at: i64,
    ) -> Result<(), sqlx::Error> {
        if mutation_ids.is_empty() {
            return Ok(());
        }
        let ids = super::encode_json(&mutation_ids)?;
        sqlx::query(
            "UPDATE mutation_undo_log
             SET expires_at = MAX(expires_at, ?1)
             WHERE mutation_id IN (SELECT value FROM json_each(?2))",
        )
        .bind(expires_at)
        .bind(ids)
        .execute(self.writer())
        .await?;
        Ok(())
    }

    /// Drop every entry whose `expires_at` is at or before `now`. Bounds
    /// the table size under heavy mutation traffic.
    pub async fn prune_expired_undo_entries(&self, now: i64) -> Result<u64, sqlx::Error> {
        let result = sqlx::query("DELETE FROM mutation_undo_log WHERE expires_at <= ?")
            .bind(now)
            .execute(self.writer())
            .await?;
        Ok(result.rows_affected())
    }
}
