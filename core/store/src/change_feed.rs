//! Commits that can change what a mail view shows, counted on the writer
//! connection so cached views know when to rebuild.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::sqlite::SqliteConnection;

/// Tables whose rows never change a mail view: logs, sync bookkeeping,
/// search and semantic indexes, the activity log, and caches the views fill
/// themselves. Every other table counts, so a new table can only cause an
/// extra rebuild, never a stale view.
const IGNORED_TABLES: &[&str] = &[
    "event_log",
    "sync_log",
    "sync_runtime_status",
    "provider_meta",
    "rule_execution_log",
    "mutation_dedup_log",
    "mutation_jobs",
    "schema_migrations",
    "search_reindex_pending",
    "semantic_chunks",
    "semantic_embeddings",
    "semantic_profiles",
    "update_facts",
    "conversation_summaries",
    "conversation_view_inputs",
    "conversation_facet_clock",
    "conversation_candidate_sets",
    "assessment_inputs",
    "assessment_thread_inputs",
    "assessment_sender_inputs",
    "contacts_dirty",
    "history_text_fingerprints",
    "assistant_conversations",
    "assistant_messages",
    "saved_activity_filters",
    "record_runs",
    "asks_projection_outbox",
    "asks_legacy_links",
];

const FACET_TABLES: &[&str] = &[
    "mail_assessments",
    "ask_view_summaries",
    "assessment_thread_inputs",
    "assessment_sender_inputs",
];

/// FTS shadow tables carry their parent's name as a prefix.
const IGNORED_PREFIXES: &[&str] = &["messages_fts", "user_activity"];

fn ignored(table: &str) -> bool {
    IGNORED_TABLES.contains(&table)
        || IGNORED_PREFIXES
            .iter()
            .any(|prefix| table.starts_with(prefix))
}

/// A count of committed transactions that touched a table a view reads.
#[derive(Debug)]
pub struct ChangeFeed {
    seq: AtomicU64,
    label_inputs: AtomicU64,
    reply_pair_inputs: AtomicU64,
    facet_inputs: AtomicU64,
    mail_changed: tokio::sync::Notify,
    /// Milliseconds after `started` of the latest counted commit.
    last_ms: AtomicU64,
    started: Instant,
}

impl Default for ChangeFeed {
    fn default() -> Self {
        Self {
            seq: AtomicU64::new(0),
            label_inputs: AtomicU64::new(0),
            reply_pair_inputs: AtomicU64::new(0),
            facet_inputs: AtomicU64::new(0),
            mail_changed: tokio::sync::Notify::new(),
            last_ms: AtomicU64::new(0),
            started: Instant::now(),
        }
    }
}

impl ChangeFeed {
    /// Moves on with every counted commit.
    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Time since the latest counted commit (since start when none).
    ///
    /// SQLite's commit hook runs just before the commit lands, so a reader
    /// should wait until the feed has been quiet briefly before trusting that
    /// it sees the change.
    pub fn quiet_for(&self) -> Duration {
        let last = Duration::from_millis(self.last_ms.load(Ordering::Acquire));
        self.started.elapsed().saturating_sub(last)
    }

    /// Wait until a commit changes a message, or the labels on one. Commits
    /// that land while nobody waits end the next wait at once. Serves one
    /// waiter.
    pub async fn mail_changed(&self) {
        self.mail_changed.notified().await;
    }

    pub(crate) fn label_inputs(&self) -> u64 {
        self.label_inputs.load(Ordering::Acquire)
    }

    pub(crate) fn reply_pair_inputs(&self) -> u64 {
        self.reply_pair_inputs.load(Ordering::Acquire)
    }

    pub(crate) fn facet_inputs(&self) -> u64 {
        self.facet_inputs.load(Ordering::Acquire)
    }

    pub(crate) fn record(&self) {
        let now = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_ms.store(now, Ordering::Release);
        self.seq.fetch_add(1, Ordering::AcqRel);
    }

    /// Count this connection's commits that touched a counted table.
    pub(crate) async fn watch(
        self: &Arc<Self>,
        connection: &mut SqliteConnection,
    ) -> Result<(), sqlx::Error> {
        const VIEW: u8 = 1;
        const LABEL_INPUTS: u8 = 2;
        const REPLY_PAIR_INPUTS: u8 = 4;
        const FACET_INPUTS: u8 = 8;
        let touched = Arc::new(AtomicU8::new(0));
        let mut handle = connection.lock_handle().await?;
        let on_update = Arc::clone(&touched);
        handle.set_update_hook(move |change| {
            let mut bits = 0u8;
            if matches!(change.table, "messages" | "message_labels")
                || (change.table == "labels"
                    && !matches!(change.operation, sqlx::sqlite::SqliteOperation::Update))
            {
                bits |= VIEW | LABEL_INPUTS;
            } else if !ignored(change.table) {
                bits |= VIEW;
            }
            if matches!(change.table, "messages" | "reply_pair_pending") {
                bits |= REPLY_PAIR_INPUTS;
            }
            if FACET_TABLES.contains(&change.table) {
                bits |= FACET_INPUTS;
            }
            if bits != 0 {
                on_update.fetch_or(bits, Ordering::Release);
            }
        });
        let on_commit = Arc::clone(&touched);
        let feed = Arc::clone(self);
        handle.set_commit_hook(move || {
            let changes = on_commit.swap(0, Ordering::AcqRel);
            if changes & LABEL_INPUTS != 0 {
                feed.label_inputs.fetch_add(1, Ordering::AcqRel);
                feed.mail_changed.notify_one();
            }
            if changes & REPLY_PAIR_INPUTS != 0 {
                feed.reply_pair_inputs.fetch_add(1, Ordering::AcqRel);
            }
            if changes & FACET_INPUTS != 0 {
                feed.facet_inputs.fetch_add(1, Ordering::AcqRel);
            }
            if changes & VIEW != 0 {
                feed.record();
            }
            true
        });
        handle.set_rollback_hook(move || touched.store(0, Ordering::Release));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::*;
    use crate::Store;

    /// Sync rewrites every label and its counts, and saves its cursor, on
    /// every pass. Unchanged values must not count, or an idle daemon
    /// rebuilds every cached view after each sync.
    #[tokio::test]
    async fn repeating_unchanged_sync_writes_counts_nothing() {
        use mxr_core::id::LabelId;
        use mxr_core::types::{Label, LabelKind, SyncCursor};

        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut label = Label {
            id: LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
            account_id: account.id.clone(),
            name: "Inbox".into(),
            kind: LabelKind::System,
            color: None,
            provider_id: "INBOX".into(),
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        let cursor = SyncCursor::from_bytes(br#"{"v":"1","history_id":42}"#.to_vec());
        store.upsert_label(&label).await.unwrap();
        store.recalculate_label_counts(&account.id).await.unwrap();
        store.set_sync_cursor(&account.id, &cursor).await.unwrap();

        let feed = store.change_feed();
        let settled = feed.seq();
        store.upsert_label(&label).await.unwrap();
        store.recalculate_label_counts(&account.id).await.unwrap();
        store.set_sync_cursor(&account.id, &cursor).await.unwrap();
        assert_eq!(feed.seq(), settled, "nothing changed");

        label.name = "Inbox (renamed)".into();
        store.upsert_label(&label).await.unwrap();
        assert!(feed.seq() > settled, "a renamed label is a change");
        let renamed = feed.seq();
        let label_inputs = feed.label_inputs();
        let moved = SyncCursor::from_bytes(br#"{"v":"1","history_id":43}"#.to_vec());
        store.set_sync_cursor(&account.id, &moved).await.unwrap();
        assert!(feed.seq() > renamed, "a moved cursor is a write");
        assert_eq!(feed.label_inputs(), label_inputs);
        assert_eq!(
            store
                .list_sync_cursors()
                .await
                .unwrap()
                .get(&account.id)
                .map(SyncCursor::as_bytes),
            Some(moved.as_bytes())
        );
    }

    #[tokio::test]
    async fn label_inputs_track_local_changes_but_ignore_rollbacks() {
        use mxr_core::{EventSource, Label, LabelId, LabelKind};

        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("store.db")).await.unwrap();
        let wait = std::time::Duration::from_secs(5);
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let feed = store.change_feed();
        let message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        let start = feed.label_inputs();
        store.upsert_envelope(&message).await.unwrap();
        let inserted = feed.label_inputs();
        assert!(inserted > start);
        let label = Label {
            id: LabelId::new(),
            account_id: account.id,
            name: "Work".into(),
            kind: LabelKind::User,
            color: None,
            provider_id: "work".into(),
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        store.upsert_label(&label).await.unwrap();
        let created = store.label_inputs_landed(wait).await.unwrap();
        assert!(created > inserted);
        store
            .add_message_label(&message.id, &label.id, EventSource::User)
            .await
            .unwrap();
        let linked = feed.label_inputs();
        assert!(linked > created);
        let view = feed.seq();
        store
            .recalculate_label_counts(&label.account_id)
            .await
            .unwrap();
        assert!(feed.seq() > view);
        assert_eq!(store.label_inputs_landed(wait).await, Some(linked));
        store
            .set_read(&message.id, true, EventSource::User)
            .await
            .unwrap();
        let read = feed.label_inputs();
        assert!(read > linked);
        let mut tx = store.writer().begin().await.unwrap();
        sqlx::query("UPDATE messages SET flags = 0")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            store
                .label_inputs_landed(std::time::Duration::from_millis(50))
                .await,
            None
        );
        tx.rollback().await.unwrap();
        assert_eq!(feed.label_inputs(), read);
        store
            .remove_message_label(&message.id, &label.id, EventSource::User)
            .await
            .unwrap();
        assert!(feed.label_inputs() > read);
    }

    /// A transaction holds the writer through its commit, so the landed
    /// count waits for it, and then includes it. Needs a file-backed store:
    /// the in-memory one shares a single connection for reads and writes.
    #[tokio::test]
    async fn the_landed_count_waits_for_a_commit_in_flight() {
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("store.db")).await.unwrap();
        let before = store
            .changes_landed(Duration::from_secs(5))
            .await
            .expect("an idle writer");

        let mut tx = store.writer().begin().await.unwrap();
        sqlx::query("UPDATE accounts SET name = 'x' WHERE 0")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            store.changes_landed(Duration::from_millis(50)).await,
            None,
            "a transaction holds the writer"
        );
        tx.rollback().await.unwrap();

        store.insert_account(&test_account()).await.unwrap();
        let after = store
            .changes_landed(Duration::from_secs(5))
            .await
            .expect("the writer is free again");
        assert!(after > before, "the committed insert is in the count");
    }

    #[tokio::test]
    async fn reply_pair_inputs_ignores_non_message_writes() {
        use mxr_core::id::LabelId;
        use mxr_core::types::{Label, LabelKind};
        use std::time::Duration;

        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let before_reply = store
            .reply_pair_inputs_landed(Duration::from_secs(5))
            .await
            .unwrap();
        let before_view = store.changes_landed(Duration::from_secs(5)).await.unwrap();

        let label = Label {
            id: LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
            account_id: account.id.clone(),
            name: "Inbox".into(),
            kind: LabelKind::System,
            color: None,
            provider_id: "INBOX".into(),
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        store.upsert_label(&label).await.unwrap();

        assert!(
            store.changes_landed(Duration::from_secs(5)).await.unwrap() > before_view,
            "label insert counts as a view change"
        );
        assert_eq!(
            store
                .reply_pair_inputs_landed(Duration::from_secs(5))
                .await
                .unwrap(),
            before_reply,
            "label insert must not trigger reply-pair reconciliation"
        );

        let message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store.upsert_envelope(&message).await.unwrap();
        assert!(
            store
                .reply_pair_inputs_landed(Duration::from_secs(5))
                .await
                .unwrap()
                > before_reply,
            "message insert must bump reply_pair_inputs"
        );
    }
}
