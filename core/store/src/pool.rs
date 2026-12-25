use mxr_core::types::Role;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, SqlitePool};

use crate::ChangeFeed;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

/// SQLite-level busy retry. Multiple connections can be told to wait
/// for the writer lock instead of erroring with SQLITE_BUSY. Pairs with
/// the pool-level `acquire_timeout` below: the pool decides how long a
/// task waits for a connection, and `busy_timeout` decides how long
/// SQLite itself waits for the underlying lock once it has one.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Pool-level wait. The default is 30s; we bump it because the writer
/// pool is single-connection and serializes all writes — sync, contacts
/// refresh, mutations, snooze wakes, reply-pair reconciler. Under
/// realistic load these queue behind a long aggregate (contacts
/// refresh) and the default trips, surfacing as cascading "Sync error /
/// Mutation Failed / Contacts refresh error" entries.
const POOL_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(90);

const READER_CACHE_SIZE: &str = "-2048";
const WRITER_CACHE_SIZE: &str = "-1024";
const SQLITE_SOFT_HEAP_LIMIT: &str = "12582912";
const SQLITE_JOURNAL_SIZE_LIMIT: &str = "67108864";
const STATEMENT_CACHE_CAPACITY: usize = 16;
const READER_MAX_CONNECTIONS: u32 = 4;
const READER_IDLE_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(unix)]
fn restrict_db_file_permissions(db_path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for suffix in ["", "-wal", "-shm"] {
        let mut path = db_path.as_os_str().to_os_string();
        if !suffix.is_empty() {
            path.push(suffix);
        }
        let path = std::path::PathBuf::from(path);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if !meta.file_type().is_symlink() {
                if let Err(error) =
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                {
                    tracing::warn!(path = %path.display(), %error, "failed to set 0600 permissions on SQLite file");
                }
            }
        }
    }
}

/// What a pool's `after_connect` callback returns.
type ConnectFuture<'c> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), sqlx::Error>> + Send + 'c>>;

/// Install the change hooks on each writer connection the pool opens.
fn watch_changes(
    changes: &Arc<ChangeFeed>,
) -> impl for<'c> Fn(
    &'c mut sqlx::SqliteConnection,
    sqlx::pool::PoolConnectionMetadata,
) -> ConnectFuture<'c>
       + Send
       + Sync
       + 'static {
    let changes = Arc::clone(changes);
    move |connection, _| {
        let changes = Arc::clone(&changes);
        Box::pin(async move { changes.watch(connection).await })
    }
}

pub struct Store {
    writer: SqlitePool,
    /// Commits on `writer` that can change a mail view.
    changes: Arc<ChangeFeed>,
    resource_dir: std::path::PathBuf,
    reader: SqlitePool,
    /// Reads and writes share the writer's one connection (in-memory and
    /// backup stores). An in-memory database survives that connection
    /// being replaced because `_memory_anchor` keeps it open.
    shared_connection: bool,
    /// An idle connection to an in-memory database, held so the database
    /// outlives whichever connection the pool currently has. `None` for a
    /// database on disk.
    _memory_anchor: Option<sqlx::SqliteConnection>,
    /// Serialises the cleanup of a deleted message's files and index
    /// entries with sync storing messages, so a message id that comes back
    /// (an IMAP UID reused for a new message) is never cleaned up as the
    /// deleted one. See `lock_message_cleanup`.
    pub(crate) message_cleanup: tokio::sync::Mutex<()>,
    pub(crate) contacts_refresh: tokio::sync::Mutex<()>,
    pub(crate) facets: crate::facet_cache::FacetCache,
}

impl Store {
    pub fn draft_attachment_dir(&self) -> &Path {
        &self.resource_dir
    }
    pub async fn new(db_path: &Path) -> Result<Self, sqlx::Error> {
        if db_path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(sqlx::Error::Protocol(
                "Database path must not be a symlink".into(),
            ));
        }
        crate::workspace_lease::retain_shared(db_path)
            .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
        let db_url = format!("sqlite:{}", db_path.display());

        let write_opts = SqliteConnectOptions::from_str(&db_url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .pragma("fullfsync", "ON")
            .busy_timeout(BUSY_TIMEOUT)
            .pragma("foreign_keys", "ON")
            .pragma("cache_size", WRITER_CACHE_SIZE)
            .pragma("temp_store", "MEMORY")
            .pragma("soft_heap_limit", SQLITE_SOFT_HEAP_LIMIT)
            .pragma("journal_size_limit", SQLITE_JOURNAL_SIZE_LIMIT)
            .statement_cache_capacity(STATEMENT_CACHE_CAPACITY);

        let changes = Arc::new(ChangeFeed::default());
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .max_lifetime(None)
            .idle_timeout(None)
            .acquire_timeout(POOL_ACQUIRE_TIMEOUT)
            .after_connect(watch_changes(&changes))
            .connect_with(write_opts)
            .await?;

        #[cfg(unix)]
        restrict_db_file_permissions(db_path);

        let read_opts = SqliteConnectOptions::from_str(&db_url)?
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(BUSY_TIMEOUT)
            .pragma("foreign_keys", "ON")
            .pragma("cache_size", READER_CACHE_SIZE)
            .pragma("temp_store", "MEMORY")
            .pragma("soft_heap_limit", SQLITE_SOFT_HEAP_LIMIT)
            .statement_cache_capacity(STATEMENT_CACHE_CAPACITY)
            .read_only(true);

        let reader = SqlitePoolOptions::new()
            .max_connections(READER_MAX_CONNECTIONS)
            .min_connections(0)
            .max_lifetime(None)
            .idle_timeout(Some(READER_IDLE_TIMEOUT))
            .acquire_timeout(POOL_ACQUIRE_TIMEOUT)
            .connect_with(read_opts)
            .await?;

        let store = Self {
            writer,
            changes,
            reader,
            shared_connection: false,
            _memory_anchor: None,
            resource_dir: db_path.with_extension("draft-attachments"),
            message_cleanup: tokio::sync::Mutex::new(()),
            contacts_refresh: tokio::sync::Mutex::new(()),
            facets: crate::facet_cache::FacetCache::default(),
        };
        store.run_migrations().await?;
        #[cfg(unix)]
        restrict_db_file_permissions(db_path);
        if let Err(error) = store.optimize_all_tables().await {
            tracing::warn!(%error, "initial PRAGMA optimize failed");
        }
        Ok(store)
    }

    /// `PRAGMA optimize=0x10002`: SQLite's advice for a long-lived connection on
    /// open. 0x10000 checks every table, not only those this connection has
    /// queried, so the first run after an upgrade analyses tables the new
    /// indexes touch. SQLite caps the ANALYZE it runs with a temporary
    /// `analysis_limit`, so this holds the single writer connection briefly.
    async fn optimize_all_tables(&self) -> Result<(), sqlx::Error> {
        sqlx::raw_sql("PRAGMA optimize=0x10002")
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    /// `PRAGMA optimize`: the periodic form for a long-lived connection. Usually
    /// a no-op; when a table has changed size enough it re-analyses it under a
    /// capped `analysis_limit`. It writes `sqlite_stat1`, so it goes through the
    /// writer (the readers are read-only) and queues behind other writes like
    /// any of them.
    pub async fn optimize(&self) -> Result<(), sqlx::Error> {
        sqlx::raw_sql("PRAGMA optimize")
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    pub async fn shrink_memory(&self) -> Result<(), sqlx::Error> {
        use sqlx::Connection;
        let mut writer = self.writer.acquire().await?;
        writer.clear_cached_statements().await?;
        sqlx::raw_sql("PRAGMA shrink_memory")
            .execute(&mut *writer)
            .await?;
        drop(writer);
        if !self.shared_connection {
            let idle = self.reader.num_idle();
            let mut conns = Vec::with_capacity(idle);
            for _ in 0..idle {
                let Some(conn) = self.reader.try_acquire() else {
                    break;
                };
                conns.push(conn);
            }
            for mut conn in conns {
                let _ = conn.clear_cached_statements().await;
                let _ = sqlx::raw_sql("PRAGMA shrink_memory")
                    .execute(&mut *conn)
                    .await;
            }
        }
        Ok(())
    }

    pub(crate) async fn fresh_backup(db_path: &Path) -> Result<Self, sqlx::Error> {
        if db_path.exists() {
            return Err(sqlx::Error::Protocol(
                "Backup staging database already exists".into(),
            ));
        }
        let options = SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Delete)
            .synchronous(SqliteSynchronous::Full)
            .pragma("foreign_keys", "ON")
            .pragma("temp_store", "MEMORY");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        let store = Self {
            writer: pool.clone(),
            changes: Arc::new(ChangeFeed::default()),
            reader: pool,
            shared_connection: true,
            _memory_anchor: None,
            resource_dir: db_path.with_extension("draft-attachments"),
            message_cleanup: tokio::sync::Mutex::new(()),
            contacts_refresh: tokio::sync::Mutex::new(()),
            facets: crate::facet_cache::FacetCache::default(),
        };
        store.run_migrations().await?;
        Ok(store)
    }

    /// A freshly migrated database that lives only in memory.
    ///
    /// Migrating takes about a second, and a test process opens hundreds of
    /// these, so the first call migrates once and every call copies that
    /// database into its own.
    pub async fn in_memory() -> Result<Self, sqlx::Error> {
        static MIGRATED: tokio::sync::OnceCell<Vec<u8>> = tokio::sync::OnceCell::const_new();
        let migrated = MIGRATED
            .get_or_try_init(|| async {
                let (store, _) = Self::empty_in_memory().await?;
                store.run_migrations().await?;
                let mut connection = store.writer.acquire().await?;
                Ok::<_, sqlx::Error>(connection.serialize(None).await?.to_vec())
            })
            .await?;

        let (store, name) = Self::empty_in_memory().await?;
        let mut scratch = SqliteConnectOptions::from_str("sqlite::memory:")?
            .connect()
            .await?;
        scratch
            .deserialize(None, migrated.as_slice().try_into()?, false)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "VACUUM INTO 'file:{name}?mode=memory&cache=shared'"
        )))
        .execute(&mut scratch)
        .await?;
        sqlx::Connection::close(scratch).await?;
        Ok(store)
    }

    /// An empty memory database and the name it is shared under.
    async fn empty_in_memory() -> Result<(Self, String), sqlx::Error> {
        let name = format!("mxr-memory-{}", uuid::Uuid::now_v7());
        let opts = SqliteConnectOptions::new()
            .filename(format!("file:{name}"))
            .in_memory(true)
            .shared_cache(true)
            .journal_mode(SqliteJournalMode::Wal)
            .pragma("foreign_keys", "ON");

        let memory_anchor = opts.connect().await?;

        let changes = Arc::new(ChangeFeed::default());
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .max_lifetime(None)
            .idle_timeout(None)
            .after_connect(watch_changes(&changes))
            .connect_with(opts)
            .await?;

        let store = Self {
            resource_dir: std::env::temp_dir()
                .join(format!("mxr-draft-attachments-{}", uuid::Uuid::now_v7())),
            writer: pool.clone(),
            changes,
            reader: pool,
            shared_connection: true,
            _memory_anchor: Some(memory_anchor),
            message_cleanup: tokio::sync::Mutex::new(()),
            contacts_refresh: tokio::sync::Mutex::new(()),
            facets: crate::facet_cache::FacetCache::default(),
        };
        Ok((store, name))
    }

    pub(crate) async fn run_migrations(&self) -> Result<(), sqlx::Error> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    INTEGER PRIMARY KEY,
                name       TEXT NOT NULL,
                applied_at INTEGER NOT NULL
            )",
        )
        .execute(&self.writer)
        .await?;

        for migration in MIGRATIONS {
            self.apply_migration(migration).await?;
        }
        self.backfill_account_identity().await?;
        self.repair_unsubscribe_receipts_foreign_key().await?;

        self.validate_schema().await?;
        Ok(())
    }

    async fn apply_migration(&self, migration: &Migration) -> Result<(), sqlx::Error> {
        if self.is_migration_applied(migration.version).await? {
            return Ok(());
        }

        // The earlier draft wrapped each migration in a sqlx Transaction and
        // ran column-exists checks against `&mut *tx`, but that propagated a
        // higher-ranked Send bound through the daemon's request-handler future
        // (server.rs:202 spawns into a tokio JoinSet and the bound poisoned
        // unrelated handlers). Use the writer pool directly:
        // `add_column_if_missing` is idempotent, embedded SQL files are kept
        // rerunnable, and the few table-rewrite migrations use custom
        // recovery below. The schema_migrations stamp is the last write.
        match migration.kind {
            MigrationKind::Sql(sql) => {
                sqlx::raw_sql(sql).execute(&self.writer).await?;
            }
            MigrationKind::AddColumn { table, column, sql } => {
                self.add_column_if_missing(table, column, sql).await?;
            }
            MigrationKind::Composite(steps) => {
                for step in steps.iter() {
                    match step {
                        MigrationStep::Sql(sql) => {
                            sqlx::raw_sql(sqlx::AssertSqlSafe(*sql))
                                .execute(&self.writer)
                                .await?;
                        }
                        MigrationStep::AddColumn { table, column, sql } => {
                            self.add_column_if_missing(table, column, sql).await?;
                        }
                    }
                }
            }
            MigrationKind::DecisionLogStableId => {
                self.apply_decision_log_stable_id_migration().await?;
            }
            MigrationKind::LabelRole => {
                self.apply_label_role_migration().await?;
            }
        }

        let applied_at = chrono::Utc::now().timestamp();
        sqlx::query("INSERT INTO schema_migrations (version, name, applied_at) VALUES (?, ?, ?)")
            .bind(migration.version as i64)
            .bind(migration.name)
            .bind(applied_at)
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    async fn add_column_if_missing(
        &self,
        table: &str,
        column: &str,
        sql: &str,
    ) -> Result<(), sqlx::Error> {
        if !self.column_exists(table, column).await? {
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&self.writer)
                .await?;
        }
        Ok(())
    }

    async fn is_migration_applied(&self, version: u32) -> Result<bool, sqlx::Error> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT version FROM schema_migrations WHERE version = ?")
                .bind(version as i64)
                .fetch_optional(&self.writer)
                .await?;
        Ok(row.is_some())
    }

    async fn column_exists(&self, table: &str, column: &str) -> Result<bool, sqlx::Error> {
        let query = format!("PRAGMA table_info({table})");
        let rows = sqlx::query_as::<_, (i64, String, String, i64, Option<String>, i64)>(
            sqlx::AssertSqlSafe(query.as_str()),
        )
        .fetch_all(&self.writer)
        .await?;
        Ok(rows.iter().any(|(_, name, _, _, _, _)| name == column))
    }

    async fn table_exists(&self, table: &str) -> Result<bool, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_schema WHERE type = 'table' AND name = ?")
                .bind(table)
                .fetch_optional(&self.writer)
                .await?;
        Ok(row.is_some())
    }

    /// Stores `labels.role` and fills the rows synced before it existed from
    /// the system label names. Providers report the role at sync from here on, so the name
    /// table is only read here, once.
    async fn apply_label_role_migration(&self) -> Result<(), sqlx::Error> {
        self.add_column_if_missing("labels", "role", "ALTER TABLE labels ADD COLUMN role TEXT")
            .await?;
        self.backfill_label_roles_from_names().await?;
        Ok(())
    }

    /// Sets `role` on System labels that have none, from their names. Migration
    /// 105 runs it on existing databases. A backup taken before 105 runs it on
    /// its copy, because those labels arrive with no role.
    pub(crate) async fn backfill_label_roles_from_names(&self) -> Result<(), sqlx::Error> {
        for role in Role::system_mailboxes() {
            for name in role.system_label_names() {
                sqlx::query(
                    "UPDATE labels SET role = ?
                     WHERE kind = 'system' AND role IS NULL AND lower(name) = ?",
                )
                .bind(role.storage_name())
                .bind(*name)
                .execute(&self.writer)
                .await?;
            }
        }
        Ok(())
    }

    async fn apply_decision_log_stable_id_migration(&self) -> Result<(), sqlx::Error> {
        let has_decision_log = self.table_exists("decision_log").await?;
        let has_temp = self.table_exists("decision_log_v2").await?;
        let rewrite_sql = match (has_decision_log, has_temp) {
            (true, true) => DECISION_LOG_DROP_TEMP_AND_REBUILD_SQL,
            (true, false) => DECISION_LOG_REBUILD_SQL,
            (false, true) => DECISION_LOG_PROMOTE_TEMP_SQL,
            (false, false) => DECISION_LOG_CREATE_FINAL_SQL,
        };

        self.run_decision_log_rewrite(rewrite_sql).await?;
        sqlx::raw_sql(DECISION_LOG_INDEX_SQL)
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    async fn run_decision_log_rewrite(&self, sql: &str) -> Result<(), sqlx::Error> {
        sqlx::raw_sql("PRAGMA foreign_keys = OFF")
            .execute(&self.writer)
            .await?;

        let result = async {
            sqlx::raw_sql("BEGIN IMMEDIATE")
                .execute(&self.writer)
                .await?;
            if let Err(error) = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&self.writer)
                .await
            {
                let _ = sqlx::raw_sql("ROLLBACK").execute(&self.writer).await;
                return Err(error);
            }
            if let Err(error) = sqlx::raw_sql("COMMIT").execute(&self.writer).await {
                let _ = sqlx::raw_sql("ROLLBACK").execute(&self.writer).await;
                return Err(error);
            }
            Ok(())
        }
        .await;

        let foreign_keys_result = sqlx::raw_sql("PRAGMA foreign_keys = ON")
            .execute(&self.writer)
            .await;
        match (result, foreign_keys_result) {
            (Err(error), _) => Err(error),
            (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(_)) => Ok(()),
        }
    }

    async fn validate_schema(&self) -> Result<(), sqlx::Error> {
        for (table, columns) in REQUIRED_COLUMNS {
            for column in *columns {
                if !self.column_exists(table, column).await? {
                    return Err(sqlx::Error::Protocol(format!(
                        "store schema is missing required column {table}.{column}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Commits that can change a mail view; see [`ChangeFeed`].
    pub fn change_feed(&self) -> &ChangeFeed {
        &self.changes
    }

    pub fn writer(&self) -> &SqlitePool {
        &self.writer
    }

    /// The change feed's count once no write is in flight, or `None` if the
    /// writer stays busy for `wait`.
    ///
    /// SQLite's commit hook counts a commit before readers can see it, so the
    /// count alone may include a commit a read would miss. The writer pool
    /// has one connection, and sqlx hands it on only once its last holder is
    /// done with it, a cancelled or closing commit included. Holding it,
    /// nothing can be mid-commit, so every commit in the count is visible.
    ///
    /// A store whose one connection serves reads too waits without a limit.
    /// That guarded an in-memory database before `_memory_anchor` kept it
    /// alive across a dropped connection; the limit could now apply here too.
    pub async fn changes_landed(&self, wait: Duration) -> Option<u64> {
        self.landed_sequence(wait, ChangeFeed::seq).await
    }

    pub async fn label_inputs_landed(&self, wait: Duration) -> Option<u64> {
        self.landed_sequence(wait, ChangeFeed::label_inputs).await
    }

    pub async fn reply_pair_inputs_landed(&self, wait: Duration) -> Option<u64> {
        self.landed_sequence(wait, ChangeFeed::reply_pair_inputs)
            .await
    }

    pub(crate) async fn facet_inputs_landed(&self, wait: Duration) -> Option<u64> {
        self.landed_sequence(wait, ChangeFeed::facet_inputs).await
    }

    async fn landed_sequence(&self, wait: Duration, read: fn(&ChangeFeed) -> u64) -> Option<u64> {
        let writer = if self.shared_connection {
            self.writer.acquire().await.ok()?
        } else {
            tokio::time::timeout(wait, self.writer.acquire())
                .await
                .ok()?
                .ok()?
        };
        let seq = read(&self.changes);
        drop(writer);
        Some(seq)
    }

    pub fn reader(&self) -> &SqlitePool {
        &self.reader
    }
}

struct Migration {
    version: u32,
    name: &'static str,
    kind: MigrationKind,
}

enum MigrationKind {
    Sql(&'static str),
    AddColumn {
        table: &'static str,
        column: &'static str,
        sql: &'static str,
    },
    Composite(&'static [MigrationStep]),
    DecisionLogStableId,
    LabelRole,
}

enum MigrationStep {
    Sql(&'static str),
    AddColumn {
        table: &'static str,
        column: &'static str,
        sql: &'static str,
    },
}

const SEMANTIC_SEARCH_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS semantic_profiles (
    id                 TEXT PRIMARY KEY,
    profile_name       TEXT NOT NULL UNIQUE,
    backend            TEXT NOT NULL,
    model_revision     TEXT NOT NULL,
    dimensions         INTEGER NOT NULL,
    status             TEXT NOT NULL,
    installed_at       INTEGER,
    activated_at       INTEGER,
    last_indexed_at    INTEGER,
    progress_completed INTEGER NOT NULL DEFAULT 0,
    progress_total     INTEGER NOT NULL DEFAULT 0,
    last_error         TEXT
);

CREATE TABLE IF NOT EXISTS semantic_chunks (
    id            TEXT PRIMARY KEY,
    message_id    TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    source_kind   TEXT NOT NULL,
    ordinal       INTEGER NOT NULL,
    normalized    TEXT NOT NULL,
    content_hash  TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    UNIQUE(message_id, source_kind, ordinal)
);

CREATE INDEX IF NOT EXISTS idx_semantic_chunks_message_id
    ON semantic_chunks(message_id);

CREATE TABLE IF NOT EXISTS semantic_embeddings (
    chunk_id      TEXT NOT NULL REFERENCES semantic_chunks(id) ON DELETE CASCADE,
    profile_id    TEXT NOT NULL REFERENCES semantic_profiles(id) ON DELETE CASCADE,
    dimensions    INTEGER NOT NULL,
    vector_blob   BLOB NOT NULL,
    status        TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    PRIMARY KEY (chunk_id, profile_id)
);

CREATE INDEX IF NOT EXISTS idx_semantic_embeddings_profile_id
    ON semantic_embeddings(profile_id);
"#;

const ATTACHMENTS_INLINE_METADATA_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "attachments",
        column: "disposition",
        sql: "ALTER TABLE attachments ADD COLUMN disposition TEXT NOT NULL DEFAULT 'unspecified'",
    },
    MigrationStep::AddColumn {
        table: "attachments",
        column: "content_id",
        sql: "ALTER TABLE attachments ADD COLUMN content_id TEXT",
    },
    MigrationStep::AddColumn {
        table: "attachments",
        column: "content_location",
        sql: "ALTER TABLE attachments ADD COLUMN content_location TEXT",
    },
    MigrationStep::Sql(
        "CREATE INDEX IF NOT EXISTS idx_attachments_content_id ON attachments(content_id)",
    ),
];

const MESSAGE_ANALYTICS_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "messages",
        column: "direction",
        sql: "ALTER TABLE messages ADD COLUMN direction TEXT NOT NULL DEFAULT 'unknown' \
              CHECK (direction IN ('inbound', 'outbound', 'unknown'))",
    },
    MigrationStep::AddColumn {
        table: "messages",
        column: "list_id",
        sql: "ALTER TABLE messages ADD COLUMN list_id TEXT",
    },
    MigrationStep::AddColumn {
        table: "messages",
        column: "body_word_count",
        sql: "ALTER TABLE messages ADD COLUMN body_word_count INTEGER",
    },
    MigrationStep::AddColumn {
        table: "messages",
        column: "body_quoted_lines",
        sql: "ALTER TABLE messages ADD COLUMN body_quoted_lines INTEGER",
    },
    MigrationStep::Sql(
        "CREATE INDEX IF NOT EXISTS idx_messages_account_direction_date \
         ON messages(account_id, direction, date DESC); \
         CREATE INDEX IF NOT EXISTS idx_messages_list_id \
         ON messages(list_id) WHERE list_id IS NOT NULL; \
         CREATE INDEX IF NOT EXISTS idx_messages_from_date \
         ON messages(from_email, date DESC); \
         CREATE INDEX IF NOT EXISTS idx_attachments_mime \
         ON attachments(mime_type)",
    ),
];

const CONTACT_STYLE_DRIFT_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "contact_style",
        column: "drift_detected",
        sql: "ALTER TABLE contact_style ADD COLUMN drift_detected INTEGER NOT NULL DEFAULT 0",
    },
    MigrationStep::AddColumn {
        table: "contact_style",
        column: "drift_reason",
        sql: "ALTER TABLE contact_style ADD COLUMN drift_reason TEXT",
    },
    MigrationStep::AddColumn {
        table: "contact_style",
        column: "drift_detected_at",
        sql: "ALTER TABLE contact_style ADD COLUMN drift_detected_at INTEGER",
    },
];

const DRAFT_STATUS_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "drafts",
        column: "status",
        sql: "ALTER TABLE drafts ADD COLUMN status TEXT NOT NULL DEFAULT 'draft' \
              CHECK (status IN ('draft', 'sending', 'sent'))",
    },
    MigrationStep::AddColumn {
        table: "drafts",
        column: "status_updated_at",
        sql: "ALTER TABLE drafts ADD COLUMN status_updated_at INTEGER",
    },
    MigrationStep::AddColumn {
        table: "drafts",
        column: "message_id_header",
        sql: "ALTER TABLE drafts ADD COLUMN message_id_header TEXT",
    },
    MigrationStep::Sql(
        "CREATE INDEX IF NOT EXISTS idx_drafts_status ON drafts(account_id, status)",
    ),
];

const DECISION_LOG_CREATE_FINAL_SQL: &str = r#"
CREATE TABLE decision_log (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    thread_id           TEXT NOT NULL,
    topic               TEXT,
    decision            TEXT NOT NULL,
    rationale           TEXT,
    evidence_msg_ids    TEXT NOT NULL,
    decided_at          INTEGER,
    extracted_at        INTEGER NOT NULL,
    source_hash         TEXT NOT NULL
);
"#;

const DECISION_LOG_REBUILD_SQL: &str = r#"
CREATE TABLE decision_log_v2 (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    thread_id           TEXT NOT NULL,
    topic               TEXT,
    decision            TEXT NOT NULL,
    rationale           TEXT,
    evidence_msg_ids    TEXT NOT NULL,
    decided_at          INTEGER,
    extracted_at        INTEGER NOT NULL,
    source_hash         TEXT NOT NULL
);

INSERT OR REPLACE INTO decision_log_v2
    (id, account_id, thread_id, topic, decision, rationale,
     evidence_msg_ids, decided_at, extracted_at, source_hash)
SELECT
    id, account_id, thread_id, topic, decision, rationale,
    evidence_msg_ids, decided_at, extracted_at, source_hash
FROM decision_log;

DROP TABLE decision_log;
ALTER TABLE decision_log_v2 RENAME TO decision_log;
"#;

const DECISION_LOG_DROP_TEMP_AND_REBUILD_SQL: &str = r#"
DROP TABLE decision_log_v2;
CREATE TABLE decision_log_v2 (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    thread_id           TEXT NOT NULL,
    topic               TEXT,
    decision            TEXT NOT NULL,
    rationale           TEXT,
    evidence_msg_ids    TEXT NOT NULL,
    decided_at          INTEGER,
    extracted_at        INTEGER NOT NULL,
    source_hash         TEXT NOT NULL
);

INSERT OR REPLACE INTO decision_log_v2
    (id, account_id, thread_id, topic, decision, rationale,
     evidence_msg_ids, decided_at, extracted_at, source_hash)
SELECT
    id, account_id, thread_id, topic, decision, rationale,
    evidence_msg_ids, decided_at, extracted_at, source_hash
FROM decision_log;

DROP TABLE decision_log;
ALTER TABLE decision_log_v2 RENAME TO decision_log;
"#;

const DECISION_LOG_PROMOTE_TEMP_SQL: &str = r#"
ALTER TABLE decision_log_v2 RENAME TO decision_log;
"#;

const DECISION_LOG_INDEX_SQL: &str = r#"
CREATE INDEX IF NOT EXISTS idx_decision_log_account_topic
    ON decision_log(account_id, topic);

CREATE INDEX IF NOT EXISTS idx_decision_log_account_decided
    ON decision_log(account_id, decided_at DESC);
"#;

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial",
        kind: MigrationKind::Sql(include_str!("../migrations/001_initial.sql")),
    },
    Migration {
        version: 2,
        name: "body_metadata",
        kind: MigrationKind::AddColumn {
            table: "bodies",
            column: "metadata_json",
            sql: "ALTER TABLE bodies ADD COLUMN metadata_json TEXT NOT NULL DEFAULT '{}'",
        },
    },
    Migration {
        version: 3,
        name: "sync_runtime_status",
        kind: MigrationKind::Sql(include_str!("../migrations/003_sync_runtime_status.sql")),
    },
    Migration {
        version: 4,
        name: "semantic_search",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "saved_searches",
                column: "search_mode",
                sql: "ALTER TABLE saved_searches ADD COLUMN search_mode TEXT NOT NULL DEFAULT '\"lexical\"'",
            },
            MigrationStep::Sql(SEMANTIC_SEARCH_SQL),
        ]),
    },
    Migration {
        version: 5,
        name: "inline_attachment_metadata",
        kind: MigrationKind::Composite(ATTACHMENTS_INLINE_METADATA_STEPS),
    },
    Migration {
        version: 6,
        name: "message_events",
        kind: MigrationKind::Sql(include_str!("../migrations/006_message_events.sql")),
    },
    Migration {
        version: 7,
        name: "message_analytics_columns",
        kind: MigrationKind::Composite(MESSAGE_ANALYTICS_STEPS),
    },
    Migration {
        version: 8,
        name: "account_addresses",
        kind: MigrationKind::Sql(include_str!("../migrations/008_account_addresses.sql")),
    },
    Migration {
        version: 9,
        name: "reply_pairs",
        kind: MigrationKind::Sql(include_str!("../migrations/009_reply_pairs.sql")),
    },
    Migration {
        version: 10,
        name: "contacts",
        kind: MigrationKind::Sql(include_str!("../migrations/010_contacts.sql")),
    },
    Migration {
        version: 11,
        name: "draft_status",
        kind: MigrationKind::Composite(DRAFT_STATUS_STEPS),
    },
    Migration {
        version: 12,
        name: "mutation_undo_log",
        kind: MigrationKind::Sql(include_str!("../migrations/012_mutation_undo_log.sql")),
    },
    Migration {
        version: 13,
        name: "message_flags",
        kind: MigrationKind::Sql(include_str!("../migrations/013_message_flags.sql")),
    },
    Migration {
        version: 14,
        name: "auto_reminders",
        kind: MigrationKind::Sql(include_str!("../migrations/014_auto_reminders.sql")),
    },
    Migration {
        version: 15,
        name: "scheduled_sends",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "drafts",
                column: "send_at",
                sql: "ALTER TABLE drafts ADD COLUMN send_at INTEGER",
            },
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_drafts_pending_scheduled \
                 ON drafts(send_at) \
                 WHERE send_at IS NOT NULL AND status = 'draft'",
            ),
        ]),
    },
    Migration {
        version: 16,
        name: "snippets",
        kind: MigrationKind::Sql(include_str!("../migrations/016_snippets.sql")),
    },
    Migration {
        version: 17,
        name: "draft_heartbeat",
        kind: MigrationKind::AddColumn {
            table: "drafts",
            column: "last_heartbeat_at",
            sql: "ALTER TABLE drafts ADD COLUMN last_heartbeat_at INTEGER",
        },
    },
    Migration {
        version: 18,
        name: "screener_decisions",
        kind: MigrationKind::Sql(include_str!("../migrations/018_screener_decisions.sql")),
    },
    Migration {
        version: 19,
        name: "analytics_account_date_index",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/019_analytics_account_date_index.sql"
        )),
    },
    Migration {
        version: 20,
        name: "signatures",
        kind: MigrationKind::Sql(include_str!("../migrations/020_signatures.sql")),
    },
    Migration {
        version: 21,
        name: "thread_summaries",
        kind: MigrationKind::Sql(include_str!("../migrations/021_thread_summaries.sql")),
    },
    Migration {
        version: 22,
        name: "contact_style",
        kind: MigrationKind::Sql(include_str!("../migrations/022_contact_style.sql")),
    },
    Migration {
        version: 23,
        name: "contact_relationship_summary",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/023_contact_relationship_summary.sql"
        )),
    },
    Migration {
        version: 24,
        name: "contact_commitments",
        kind: MigrationKind::Sql(include_str!("../migrations/024_contact_commitments.sql")),
    },
    Migration {
        version: 25,
        name: "user_voice_profile",
        kind: MigrationKind::Sql(include_str!("../migrations/025_user_voice_profile.sql")),
    },
    Migration {
        version: 26,
        name: "contact_style_drift",
        kind: MigrationKind::Composite(CONTACT_STYLE_DRIFT_STEPS),
    },
    Migration {
        version: 27,
        name: "draft_intent",
        kind: MigrationKind::AddColumn {
            table: "drafts",
            column: "intent",
            sql: "ALTER TABLE drafts ADD COLUMN intent TEXT NOT NULL DEFAULT 'new'",
        },
    },
    Migration {
        version: 28,
        name: "draft_safety_audit",
        kind: MigrationKind::Sql(include_str!("../migrations/028_draft_safety_audit.sql")),
    },
    Migration {
        version: 29,
        name: "draft_commitment_candidates",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/029_draft_commitment_candidates.sql"
        )),
    },
    Migration {
        version: 30,
        name: "decision_log",
        kind: MigrationKind::Sql(include_str!("../migrations/030_decision_log.sql")),
    },
    Migration {
        version: 31,
        name: "relationship_watchlist",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/031_relationship_watchlist.sql"
        )),
    },
    Migration {
        version: 32,
        name: "context_briefings",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/032_context_briefings.sql"
        )),
    },
    Migration {
        version: 33,
        name: "link_count",
        kind: MigrationKind::AddColumn {
            table: "messages",
            column: "link_count",
            sql: "ALTER TABLE messages ADD COLUMN link_count INTEGER NOT NULL DEFAULT 0",
        },
    },
    Migration {
        version: 34,
        name: "decision_log_stable_id",
        kind: MigrationKind::DecisionLogStableId,
    },
    Migration {
        version: 35,
        name: "user_activity",
        kind: MigrationKind::Sql(include_str!("../migrations/035_user_activity.sql")),
    },
    Migration {
        version: 36,
        name: "user_activity_fts",
        kind: MigrationKind::Sql(include_str!("../migrations/036_user_activity_fts.sql")),
    },
    Migration {
        version: 37,
        name: "saved_activity_filters",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/037_saved_activity_filters.sql"
        )),
    },
    Migration {
        version: 38,
        name: "calendar_invites",
        kind: MigrationKind::Sql(include_str!("../migrations/038_calendar_invites.sql")),
    },
    Migration {
        version: 39,
        name: "draft_inline_calendar_reply",
        kind: MigrationKind::AddColumn {
            table: "drafts",
            column: "inline_calendar_reply_json",
            sql: "ALTER TABLE drafts ADD COLUMN inline_calendar_reply_json TEXT",
        },
    },
    Migration {
        version: 40,
        name: "mutation_dedup_log",
        kind: MigrationKind::Sql(include_str!("../migrations/040_mutation_dedup_log.sql")),
    },
    Migration {
        version: 41,
        name: "message_keywords",
        kind: MigrationKind::Sql(include_str!("../migrations/041_message_keywords.sql")),
    },
    Migration {
        version: 42,
        name: "deliveries",
        kind: MigrationKind::Sql(include_str!("../migrations/042_deliveries.sql")),
    },
    Migration {
        version: 43,
        name: "sent_draft_receipts",
        kind: MigrationKind::Sql(include_str!("../migrations/043_sent_draft_receipts.sql")),
    },
    Migration {
        version: 44,
        name: "triage_cache",
        kind: MigrationKind::Sql(include_str!("../migrations/044_triage_cache.sql")),
    },
    Migration {
        version: 45,
        name: "mutation_jobs",
        kind: MigrationKind::Sql(include_str!("../migrations/045_mutation_jobs.sql")),
    },
    Migration {
        version: 46,
        name: "scheduled_send_attempts",
        kind: MigrationKind::Sql(include_str!("../migrations/046_scheduled_send_attempts.sql")),
    },
    Migration {
        version: 47,
        name: "message_id_header_index",
        kind: MigrationKind::Sql(include_str!("../migrations/047_message_id_header_index.sql")),
    },
    Migration {
        version: 48,
        name: "draft_from_address",
        kind: MigrationKind::AddColumn {
            table: "drafts",
            column: "from_addr",
            sql: "ALTER TABLE drafts ADD COLUMN from_addr TEXT",
        },
    },
    Migration {
        version: 49,
        name: "draft_html_content",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "drafts",
                column: "body_html",
                sql: "ALTER TABLE drafts ADD COLUMN body_html TEXT",
            },
            MigrationStep::AddColumn {
                table: "drafts",
                column: "body_text",
                sql: "ALTER TABLE drafts ADD COLUMN body_text TEXT",
            },
            MigrationStep::AddColumn {
                table: "drafts",
                column: "inline_assets",
                sql: "ALTER TABLE drafts ADD COLUMN inline_assets TEXT NOT NULL DEFAULT '[]'",
            },
            MigrationStep::AddColumn {
                table: "drafts",
                column: "content_kind",
                sql: "ALTER TABLE drafts ADD COLUMN content_kind TEXT NOT NULL DEFAULT 'markdown' \
                      CHECK (content_kind IN ('markdown', 'html'))",
            },
        ]),
    },
    Migration {
        version: 50,
        name: "provider_draft_id",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "drafts",
                column: "provider_draft_id",
                sql: "ALTER TABLE drafts ADD COLUMN provider_draft_id TEXT",
            },
            MigrationStep::AddColumn {
                table: "drafts",
                column: "provider_draft_revision",
                // Gmail's nested message ID changes on every replacement and
                // is therefore a cheap remote-edit revision marker.
                sql: "ALTER TABLE drafts ADD COLUMN provider_draft_revision TEXT",
            },
        ]),
    },
    Migration {
        version: 51,
        name: "desk_dismissals",
        kind: MigrationKind::Sql(include_str!("../migrations/051_desk_dismissals.sql")),
    },
    Migration {
        version: 52,
        name: "message_pins",
        kind: MigrationKind::Sql(include_str!("../migrations/052_message_pins.sql")),
    },
    Migration {
        version: 53,
        name: "mutation_undo_desk_state",
        kind: MigrationKind::AddColumn {
            table: "mutation_undo_log",
            column: "desk_state_json",
            sql: "ALTER TABLE mutation_undo_log ADD COLUMN desk_state_json TEXT",
        },
    },
    Migration {
        version: 54,
        name: "owed_replies_index",
        kind: MigrationKind::Sql(include_str!("../migrations/054_owed_replies_index.sql")),
    },
    Migration {
        version: 55,
        name: "history_text_fingerprints",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/055_history_text_fingerprints.sql"
        )),
    },
    Migration {
        version: 56,
        name: "reply_later_due",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "message_flags",
                column: "reply_later_due_at",
                sql: "ALTER TABLE message_flags ADD COLUMN reply_later_due_at INTEGER",
            },
            MigrationStep::AddColumn {
                table: "message_flags",
                column: "reply_later_returned_at",
                sql: "ALTER TABLE message_flags ADD COLUMN reply_later_returned_at INTEGER",
            },
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_message_flags_reply_later_due
                     ON message_flags (reply_later_due_at)
                     WHERE reply_later = 1
                       AND reply_later_due_at IS NOT NULL
                       AND reply_later_returned_at IS NULL",
            ),
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_reply_pairs_parent
                     ON reply_pairs (parent_message_id, direction)",
            ),
        ]),
    },    Migration {
        version: 57,
        name: "search_reindex_pending",
        kind: MigrationKind::Sql(include_str!(
            "../migrations/057_search_reindex_pending.sql"
        )),
    },
    Migration {
        version: 58,
        name: "message_deletion",
        kind: MigrationKind::Sql(include_str!("../migrations/058_message_deletion.sql")),
    },
    Migration {
        version: 59,
        name: "todos",
        kind: MigrationKind::Sql(include_str!("../migrations/059_todos.sql")),
    },
    Migration {
        version: 60,
        name: "mode_guide_seen",
        kind: MigrationKind::Sql(include_str!("../migrations/060_mode_guide_seen.sql")),
    },
    Migration {
        version: 61,
        name: "mode_done",
        kind: MigrationKind::Sql(include_str!("../migrations/061_mode_done.sql")),
    },
    Migration {
        version: 62,
        name: "done_watermark_by_date",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "desk_dismissals",
                column: "through_date",
                sql: "ALTER TABLE desk_dismissals ADD COLUMN through_date INTEGER NOT NULL DEFAULT 0",
            },
            MigrationStep::AddColumn {
                table: "desk_dismissals",
                column: "through_message_id",
                sql: "ALTER TABLE desk_dismissals ADD COLUMN through_message_id TEXT NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'",
            },
            MigrationStep::AddColumn {
                table: "mode_done",
                column: "through_date",
                sql: "ALTER TABLE mode_done ADD COLUMN through_date INTEGER NOT NULL DEFAULT 0",
            },
            MigrationStep::AddColumn {
                table: "mode_done",
                column: "through_message_id",
                sql: "ALTER TABLE mode_done ADD COLUMN through_message_id TEXT NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'",
            },
            MigrationStep::Sql(include_str!("../migrations/062_done_watermark_by_date.sql")),
        ]),
    },
    Migration {
        version: 63,
        name: "done_marks_covered_ids",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {
                table: "desk_dismissals",
                column: "covered_ids",
                sql: "ALTER TABLE desk_dismissals ADD COLUMN covered_ids TEXT",
            },
            MigrationStep::AddColumn {
                table: "mode_done",
                column: "covered_ids",
                sql: "ALTER TABLE mode_done ADD COLUMN covered_ids TEXT",
            },
        ]),
    },
    Migration {
        version: 64,
        name: "messages",
        kind: MigrationKind::Sql(include_str!("../migrations/064_messages.sql")),
    },
    Migration {
        version: 65,
        name: "updates",
        kind: MigrationKind::Sql(include_str!("../migrations/065_updates.sql")),
    },
    Migration {
        version: 66,
        name: "reading",
        kind: MigrationKind::Sql(include_str!("../migrations/066_reading.sql")),
    },
    Migration {
        version: 67,
        name: "records",
        kind: MigrationKind::Sql(include_str!("../migrations/067_records.sql")),
    },
    Migration {
        version: 68,
        name: "message_stored_at",
        kind: MigrationKind::AddColumn {
            table: "messages",
            column: "stored_at",
            sql: "ALTER TABLE messages ADD COLUMN stored_at INTEGER",
        },
    },
    Migration {
        version: 69,
        name: "hint_seen",
        kind: MigrationKind::Sql(
            "CREATE TABLE IF NOT EXISTS hint_seen (
                 hint_id TEXT PRIMARY KEY,
                 seen_at INTEGER NOT NULL
             );
             DROP TABLE IF EXISTS mode_guide_seen;",
        ),
    },
    Migration {
        version: 70,
        name: "arrivals",
        kind: MigrationKind::Sql(include_str!("../migrations/070_arrivals.sql")),
    },
    Migration {
        version: 71,
        name: "rule_treatments",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn {table:"rules",column:"account_id",sql:"ALTER TABLE rules ADD COLUMN account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE"},
            MigrationStep::Sql(include_str!("../migrations/071_rule_treatments.sql")),
        ]),
    },
    Migration {
        version: 72,
        name: "draft_revision",
        kind: MigrationKind::Composite(&[MigrationStep::AddColumn {
            table: "drafts", column: "revision",
            sql: include_str!("../migrations/072_draft_revision.sql"),
        }]),
    },
    Migration { version: 73, name: "draft_send_outcomes", kind: MigrationKind::Sql(include_str!("../migrations/073_draft_send_outcomes.sql")) },
    Migration { version: 74, name: "scheduled_send_revision", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "drafts", column: "scheduled_send_revision", sql: include_str!("../migrations/074_scheduled_send_revision.sql") },
        MigrationStep::Sql("UPDATE drafts SET scheduled_send_revision = revision WHERE send_at IS NOT NULL AND scheduled_send_revision IS NULL"),
    ]) },
    Migration { version: 75, name: "archive_workspace", kind: MigrationKind::Sql(include_str!("../migrations/075_archive_workspace.sql")) },
    Migration {
        version: 76,
        name: "record_renewal_cycles",
        kind: MigrationKind::Sql(include_str!("../migrations/076_record_renewal_cycles.sql")),
    },
    Migration {
        version: 77,
        name: "personal_categories",
        kind: MigrationKind::Sql(include_str!("../migrations/077_personal_categories.sql")),
    },
    Migration {
        version: 78,
        name: "todo_resolution_suggestions",
        kind: MigrationKind::Sql(include_str!("../migrations/078_todo_resolution_suggestions.sql")),
    },
    Migration {
        version: 79,
        name: "draft_attachment_resources",
        kind: MigrationKind::Composite(&[
            MigrationStep::AddColumn { table: "drafts", column: "managed_attachments", sql: "ALTER TABLE drafts ADD COLUMN managed_attachments TEXT NOT NULL DEFAULT 'null'" },
            MigrationStep::Sql(include_str!("../migrations/079_draft_attachment_resources.sql")),
        ]),
    },
    Migration { version: 80, name: "rule_category_sources", kind: MigrationKind::Composite(&[MigrationStep::AddColumn {table:"message_category_memberships",column:"manual_decision",sql:include_str!("../migrations/080_category_manual_decision.sql")},MigrationStep::Sql(include_str!("../migrations/080_rule_category_sources.sql"))]) },
    Migration { version: 81, name: "restore_recovery", kind: MigrationKind::Sql(include_str!("../migrations/081_restore_recovery.sql")) },
    Migration { version: 82, name: "todo_resolution_queue", kind: MigrationKind::Sql(include_str!("../migrations/082_todo_resolution_queue.sql")) },
    Migration { version: 83, name: "remote_authority", kind: MigrationKind::Sql(include_str!("../migrations/083_remote_authority.sql")) },
    Migration { version: 84, name: "remote_pairing_retirements", kind: MigrationKind::Sql(include_str!("../migrations/084_remote_pairing_retirements.sql")) },
    Migration { version: 85, name: "remote_send_grant", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "remote_pairings", column: "allow_send", sql: include_str!("../migrations/085_remote_pairing_send.sql") },
        MigrationStep::AddColumn { table: "remote_clients", column: "allow_send", sql: include_str!("../migrations/085_remote_client_send.sql") },
    ]) },
    Migration { version: 86, name: "reading_marginalia", kind: MigrationKind::Composite(READING_MARGINALIA_STEPS) },
    Migration { version: 87, name: "reading_highlight_paragraph", kind: MigrationKind::AddColumn { table: "reading_highlights", column: "paragraph_index", sql: include_str!("../migrations/087_reading_highlight_paragraph.sql") } },
    Migration { version: 88, name: "assistant", kind: MigrationKind::Sql(include_str!("../migrations/088_assistant.sql")) },
    Migration { version: 89, name: "activity_sources", kind: MigrationKind::Sql(include_str!("../migrations/089_activity_sources.sql")) },
    Migration { version: 90, name: "assistant_trust_and_summary", kind: MigrationKind::Composite(ASSISTANT_TRUST_AND_SUMMARY_STEPS) },
    Migration { version: 91, name: "todo_microsoft", kind: MigrationKind::Sql(include_str!("../migrations/091_todo_microsoft.sql")) },
    Migration { version: 92, name: "messages_account_thread_index", kind: MigrationKind::Sql(include_str!("../migrations/092_messages_account_thread_index.sql")) },
    Migration { version: 93, name: "unsubscribe_receipts", kind: MigrationKind::Sql(include_str!("../migrations/093_unsubscribe_receipts.sql")) },
    Migration { version: 94, name: "commitment_date_source", kind: MigrationKind::Composite(COMMITMENT_DATE_SOURCE_STEPS) },
    Migration { version: 95, name: "draft_candidate_date_source", kind: MigrationKind::Composite(DRAFT_CANDIDATE_DATE_SOURCE_STEPS) },
    Migration { version: 96, name: "account_identity", kind: MigrationKind::Composite(ACCOUNT_IDENTITY_STEPS) },
    Migration { version: 97, name: "mail_assessments", kind: MigrationKind::Sql(include_str!("../migrations/097_mail_assessments.sql")) },
    Migration { version: 98, name: "todo_corrections", kind: MigrationKind::Sql(include_str!("../migrations/098_todo_corrections.sql")) },
    Migration { version: 99, name: "asks_projection_replay", kind: MigrationKind::Sql(include_str!("../migrations/099_asks_projection_replay.sql")) },
    Migration { version: 100, name: "assessment_authority", kind: MigrationKind::Sql(include_str!("../migrations/100_assessment_authority.sql")) },
    Migration { version: 101, name: "approved_sends", kind: MigrationKind::Sql(include_str!("../migrations/101_approved_sends.sql")) },
    Migration { version: 102, name: "ask_view_summaries", kind: MigrationKind::Sql(include_str!("../migrations/102_ask_view_summaries.sql")) },
    Migration { version: 103, name: "navigation_lookups", kind: MigrationKind::Sql(include_str!("../migrations/103_navigation_lookups.sql")) },
    Migration { version: 104, name: "conversation_summaries", kind: MigrationKind::Sql(include_str!("../migrations/104_conversation_summaries.sql")) },
    Migration { version: 105, name: "label_role", kind: MigrationKind::LabelRole },
    Migration { version: 106, name: "mode_row_seen", kind: MigrationKind::Sql(include_str!("../migrations/106_mode_row_seen.sql")) },
    Migration { version: 108, name: "account_identity_tag_unique", kind: MigrationKind::Sql(include_str!("../migrations/108_account_identity_tag_unique.sql")) },
    Migration { version: 109, name: "remote_mail_workflow_grants", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "remote_pairings", column: "allow_triage", sql: "ALTER TABLE remote_pairings ADD COLUMN allow_triage INTEGER NOT NULL DEFAULT 0 CHECK(allow_triage IN (0,1))" },
        MigrationStep::AddColumn { table: "remote_pairings", column: "allow_ai", sql: "ALTER TABLE remote_pairings ADD COLUMN allow_ai INTEGER NOT NULL DEFAULT 0 CHECK(allow_ai IN (0,1))" },
        MigrationStep::AddColumn { table: "remote_clients", column: "allow_triage", sql: "ALTER TABLE remote_clients ADD COLUMN allow_triage INTEGER NOT NULL DEFAULT 0 CHECK(allow_triage IN (0,1))" },
        MigrationStep::AddColumn { table: "remote_clients", column: "allow_ai", sql: "ALTER TABLE remote_clients ADD COLUMN allow_ai INTEGER NOT NULL DEFAULT 0 CHECK(allow_ai IN (0,1))" },
    ]) },
    Migration { version: 110, name: "remote_browser_sessions", kind: MigrationKind::Sql(include_str!("../migrations/110_remote_browser_sessions.sql")) },
    Migration { version: 111, name: "message_arrivals", kind: MigrationKind::Sql(include_str!("../migrations/111_message_arrivals.sql")) },
    Migration { version: 112, name: "thread_role_pages", kind: MigrationKind::Sql(include_str!("../migrations/112_thread_role_pages.sql")) },
    Migration { version: 113, name: "thread_role_page_seek", kind: MigrationKind::Sql(include_str!("../migrations/113_thread_role_page_seek.sql")) },
    Migration { version: 114, name: "thread_role_page_upsert", kind: MigrationKind::Sql(include_str!("../migrations/114_thread_role_page_upsert.sql")) },
    Migration { version: 115, name: "message_arrivals_arrived_live", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "message_arrivals", column: "arrived_live", sql: "ALTER TABLE message_arrivals ADD COLUMN arrived_live INTEGER NOT NULL DEFAULT 0 CHECK(arrived_live IN (0,1))" },
        MigrationStep::Sql(include_str!("../migrations/115_message_arrivals_arrived_live.sql")),
    ]) },
    Migration { version: 116, name: "assessment_scope", kind: MigrationKind::Sql(include_str!("../migrations/116_assessment_scope.sql")) },
    Migration { version: 117, name: "delivery_closed_from", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "deliveries", column: "closed_from_status", sql: "ALTER TABLE deliveries ADD COLUMN closed_from_status TEXT" },
    ]) },
    Migration { version: 118, name: "superseded_asks_quiet_delete", kind: MigrationKind::Sql(include_str!("../migrations/118_superseded_asks_quiet_delete.sql")) },
    Migration { version: 119, name: "contacts_dirty", kind: MigrationKind::Sql(include_str!("../migrations/119_contacts_dirty.sql")) },
    Migration { version: 120, name: "messages_sort_date_and_normalized_msg_ids", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "messages", column: "sort_date", sql: "ALTER TABLE messages ADD COLUMN sort_date INTEGER NOT NULL DEFAULT 0" },
        MigrationStep::AddColumn { table: "messages", column: "message_id_header_norm", sql: "ALTER TABLE messages ADD COLUMN message_id_header_norm TEXT" },
        MigrationStep::AddColumn { table: "messages", column: "in_reply_to_norm", sql: "ALTER TABLE messages ADD COLUMN in_reply_to_norm TEXT" },
        MigrationStep::Sql(include_str!("../migrations/120_messages_sort_date_and_normalized_msg_ids.sql")),
    ]) },
    Migration { version: 121, name: "imap_stable_message_identity", kind: MigrationKind::Sql(include_str!("../migrations/121_imap_stable_message_identity.sql")) },
    Migration { version: 122, name: "draft_auto_sync", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "drafts", column: "sync_state", sql: "ALTER TABLE drafts ADD COLUMN sync_state TEXT NOT NULL DEFAULT 'local_only'" },
        MigrationStep::AddColumn { table: "drafts", column: "synced_local_revision", sql: "ALTER TABLE drafts ADD COLUMN synced_local_revision INTEGER" },
        MigrationStep::AddColumn { table: "drafts", column: "synced_content_hash", sql: "ALTER TABLE drafts ADD COLUMN synced_content_hash TEXT" },
        MigrationStep::AddColumn { table: "drafts", column: "sync_error", sql: "ALTER TABLE drafts ADD COLUMN sync_error TEXT" },
        MigrationStep::AddColumn { table: "drafts", column: "last_synced_at", sql: "ALTER TABLE drafts ADD COLUMN last_synced_at INTEGER" },
        MigrationStep::AddColumn { table: "drafts", column: "conflict_remote_revision", sql: "ALTER TABLE drafts ADD COLUMN conflict_remote_revision TEXT" },
        MigrationStep::AddColumn { table: "drafts", column: "conflict_remote_draft_json", sql: "ALTER TABLE drafts ADD COLUMN conflict_remote_draft_json TEXT" },
        MigrationStep::Sql(include_str!("../migrations/122_draft_auto_sync.sql")),
    ]) },
    Migration { version: 123, name: "semantic_embedding_page", kind: MigrationKind::Sql(include_str!("../migrations/123_semantic_embedding_page.sql")) },
    Migration { version: 124, name: "assessment_sender_revision", kind: MigrationKind::Sql(include_str!("../migrations/124_assessment_sender_revision.sql")) },
    Migration { version: 125, name: "unread_messages", kind: MigrationKind::Sql(include_str!("../migrations/125_unread_messages.sql")) },
    Migration { version: 126, name: "second_home", kind: MigrationKind::Sql(include_str!("../migrations/126_second_home.sql")) },
    Migration { version: 127, name: "assessment_sender_facts", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "assessment_sender_inputs", column: "facts_revision", sql: "ALTER TABLE assessment_sender_inputs ADD COLUMN facts_revision INTEGER" },
        MigrationStep::AddColumn { table: "assessment_sender_inputs", column: "facts", sql: "ALTER TABLE assessment_sender_inputs ADD COLUMN facts TEXT" },
        MigrationStep::Sql(include_str!("../migrations/127_assessment_sender_facts.sql")),
    ]) },
    Migration { version: 128, name: "learned_corrections", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "mode_corrections", column: "profile_json", sql: "ALTER TABLE mode_corrections ADD COLUMN profile_json TEXT" },
        MigrationStep::Sql(include_str!("../migrations/128_learned_corrections.sql")),
    ]) },
    Migration { version: 129, name: "remote_passkeys_and_approvals", kind: MigrationKind::Sql(include_str!("../migrations/129_remote_passkeys_and_approvals.sql")) },
    Migration { version: 130, name: "remote_admin_grant", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "remote_clients", column: "allow_admin", sql: "ALTER TABLE remote_clients ADD COLUMN allow_admin INTEGER NOT NULL DEFAULT 0 CHECK(allow_admin IN (0,1))" },
    ]) },
    Migration { version: 131, name: "remote_browser_approval_parent", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "remote_browser_approvals", column: "approved_by_client_id", sql: "ALTER TABLE remote_browser_approvals ADD COLUMN approved_by_client_id TEXT" },
    ]) },
    Migration { version: 132, name: "ask_summary_llm_verdict", kind: MigrationKind::Sql(include_str!("../migrations/132_ask_summary_llm_verdict.sql")) },
    Migration { version: 133, name: "message_importance", kind: MigrationKind::Sql(include_str!("../migrations/133_message_importance.sql")) },
    Migration { version: 134, name: "importance_act_by", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "message_importance", column: "act_by_at", sql: "ALTER TABLE message_importance ADD COLUMN act_by_at INTEGER" },
        MigrationStep::Sql(include_str!("../migrations/134_importance_act_by.sql")),
    ]) },
    Migration { version: 135, name: "clear_unchecked_todo_looks_done", kind: MigrationKind::Sql(include_str!("../migrations/135_clear_unchecked_todo_looks_done.sql")) },
    Migration { version: 136, name: "delivery_lifecycle_and_dismissals", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "deliveries", column: "stage_event_at", sql: "ALTER TABLE deliveries ADD COLUMN stage_event_at INTEGER" },
        MigrationStep::AddColumn { table: "deliveries", column: "eta_event_at", sql: "ALTER TABLE deliveries ADD COLUMN eta_event_at INTEGER" },
        MigrationStep::AddColumn { table: "deliveries", column: "shipment_id", sql: "ALTER TABLE deliveries ADD COLUMN shipment_id TEXT" },
        MigrationStep::Sql(include_str!("../migrations/136_delivery_lifecycle_and_dismissals.sql")),
    ]) },
    Migration { version: 137, name: "calendar_normalised_times", kind: MigrationKind::Composite(&[
        MigrationStep::AddColumn { table: "calendar_invites", column: "starts_at_utc", sql: "ALTER TABLE calendar_invites ADD COLUMN starts_at_utc INTEGER" },
        MigrationStep::AddColumn { table: "calendar_invites", column: "ends_at_utc", sql: "ALTER TABLE calendar_invites ADD COLUMN ends_at_utc INTEGER" },
        MigrationStep::AddColumn { table: "calendar_invites", column: "tzid", sql: "ALTER TABLE calendar_invites ADD COLUMN tzid TEXT" },
        MigrationStep::AddColumn { table: "calendar_invites", column: "all_day", sql: "ALTER TABLE calendar_invites ADD COLUMN all_day INTEGER NOT NULL DEFAULT 0" },
        MigrationStep::Sql(include_str!("../migrations/137_calendar_normalised_times.sql")),
    ]) },
    Migration { version: 138, name: "thread_role_star_removal", kind: MigrationKind::Sql(include_str!("../migrations/138_thread_role_star_removal.sql")) },
    Migration { version: 139, name: "expire_questions_stored_as_promises", kind: MigrationKind::Sql(include_str!("../migrations/139_expire_questions_stored_as_promises.sql")) },
];

/// Each account's colour slot and stored tag (blueprint 33). Both are set when
/// the account is inserted, and `Store::backfill_account_identity` fills any
/// that predate them.
const ACCOUNT_IDENTITY_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "accounts",
        column: "identity_color",
        sql: "ALTER TABLE accounts ADD COLUMN identity_color TEXT",
    },
    MigrationStep::AddColumn {
        table: "accounts",
        column: "identity_tag",
        sql: "ALTER TABLE accounts ADD COLUMN identity_tag TEXT",
    },
];

/// The same provenance on a draft's commitment candidates, which become
/// commitments when the draft sends. Dated rows already there are legacy.
const DRAFT_CANDIDATE_DATE_SOURCE_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "draft_commitment_candidates",
        column: "by_when_source",
        sql: include_str!("../migrations/095_draft_candidate_date_source.sql"),
    },
    MigrationStep::Sql(crate::commitment_date_source::BACKFILL_DRAFT_CANDIDATE_SOURCE_SQL),
];

/// Where each commitment's date came from. Rows written before the column
/// existed are backfilled from the only evidence they carry: a user's promise
/// keeps its `::promise::` id, and every other dated row was model-written.
const COMMITMENT_DATE_SOURCE_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "contact_commitments",
        column: "by_when_source",
        sql: include_str!("../migrations/094_commitment_date_source.sql"),
    },
    MigrationStep::Sql(crate::commitment_date_source::BACKFILL_BY_WHEN_SOURCE_SQL),
];

/// The user's choice to let reversible changes run without asking, and the
/// summary that replaces older messages in what the model reads once a
/// conversation outgrows its context window (the messages themselves stay).
const ASSISTANT_TRUST_AND_SUMMARY_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "assistant_conversations",
        column: "auto_approve",
        sql: "ALTER TABLE assistant_conversations ADD COLUMN auto_approve INTEGER NOT NULL DEFAULT 0 CHECK (auto_approve IN (0, 1))",
    },
    MigrationStep::AddColumn {
        table: "assistant_conversations",
        column: "summary",
        sql: "ALTER TABLE assistant_conversations ADD COLUMN summary TEXT",
    },
    MigrationStep::AddColumn {
        table: "assistant_conversations",
        column: "summary_through_seq",
        sql: "ALTER TABLE assistant_conversations ADD COLUMN summary_through_seq INTEGER",
    },
];

const READING_MARGINALIA_STEPS: &[MigrationStep] = &[
    MigrationStep::AddColumn {
        table: "reading_highlights",
        column: "origin",
        sql: "ALTER TABLE reading_highlights ADD COLUMN origin TEXT NOT NULL DEFAULT 'mxr'",
    },
    MigrationStep::AddColumn {
        table: "reading_highlights",
        column: "origin_id",
        sql: "ALTER TABLE reading_highlights ADD COLUMN origin_id TEXT",
    },
    MigrationStep::Sql(include_str!("../migrations/086_reading_marginalia.sql")),
];

const REQUIRED_COLUMNS: &[(&str, &[&str])] = &[
    (
        "bodies",
        &[
            "message_id",
            "text_plain",
            "text_html",
            "fetched_at",
            "metadata_json",
        ],
    ),
    (
        "attachments",
        &[
            "id",
            "message_id",
            "filename",
            "mime_type",
            "size_bytes",
            "local_path",
            "provider_id",
            "disposition",
            "content_id",
            "content_location",
        ],
    ),
    ("saved_searches", &["id", "name", "query", "search_mode"]),
    (
        "sync_runtime_status",
        &["account_id", "sync_in_progress", "updated_at"],
    ),
    (
        "semantic_profiles",
        &[
            "id",
            "profile_name",
            "backend",
            "model_revision",
            "dimensions",
        ],
    ),
    (
        "message_events",
        &[
            "id",
            "message_id",
            "account_id",
            "event_type",
            "source",
            "label_id",
            "occurred_at",
            "metadata_json",
        ],
    ),
    (
        "messages",
        &[
            "direction",
            "list_id",
            "body_word_count",
            "body_quoted_lines",
            "sort_date",
            "message_id_header_norm",
            "in_reply_to_norm",
        ],
    ),
    (
        "message_provider_locations",
        &[
            "account_id",
            "provider_id",
            "message_id",
            "label_ids_json",
            "updated_at",
        ],
    ),
    (
        "message_identity_aliases",
        &["account_id", "alias_id", "message_id"],
    ),
    ("account_addresses", &["account_id", "email", "is_primary"]),
    (
        "signatures",
        &["id", "name", "body", "created_at", "updated_at"],
    ),
    (
        "signature_defaults",
        &[
            "scope_key",
            "kind",
            "signature_id",
            "account_id",
            "from_email",
        ],
    ),
    (
        "reply_pairs",
        &[
            "reply_message_id",
            "parent_message_id",
            "account_id",
            "counterparty_email",
            "direction",
            "parent_received_at",
            "replied_at",
            "latency_seconds",
            "business_hours_latency_seconds",
            "created_at",
        ],
    ),
    (
        "reply_pair_pending",
        &[
            "reply_message_id",
            "in_reply_to_header",
            "account_id",
            "created_at",
        ],
    ),
    (
        "thread_summaries",
        &["thread_id", "account_id", "content_hash", "text", "model"],
    ),
    (
        "triage_cache",
        &[
            "message_id",
            "account_id",
            "thread_id",
            "prompt_version",
            "content_hash",
            "verdict",
            "verdict_line",
            "model",
        ],
    ),
    (
        "contacts",
        &[
            "account_id",
            "email",
            "display_name",
            "first_seen_at",
            "last_seen_at",
            "last_inbound_at",
            "last_outbound_at",
            "total_inbound",
            "total_outbound",
            "replied_count",
            "cadence_days_p50",
            "is_list_sender",
            "list_id",
            "refreshed_at",
        ],
    ),
    (
        "user_activity",
        &[
            "id",
            "ts",
            "account_id",
            "source",
            "action",
            "target_kind",
            "target_id",
            "tier",
            "context_json",
            "redacted",
        ],
    ),
    (
        "calendar_invites",
        &[
            "id",
            "account_id",
            "message_id",
            "method",
            "uid",
            "metadata_json",
            "raw_ics",
        ],
    ),
];

#[cfg(test)]
pub(crate) mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::Store;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::path::Path;
    use std::str::FromStr;
    use tempfile::tempdir;

    async fn open_test_writer(db_path: &Path) -> sqlx::SqlitePool {
        let url = format!("sqlite:{}", db_path.display());
        let opts = SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(false);
        SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap()
    }

    /// A store migrated only as far as `version`, as a database from that release.
    pub(crate) async fn store_at_version(db_path: &Path, version: u32) -> Store {
        let url = format!("sqlite:{}", db_path.display());
        let opts = SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(true)
            .pragma("foreign_keys", "ON");
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        let store = Store {
            writer: writer.clone(),
            changes: std::sync::Arc::new(crate::ChangeFeed::default()),
            reader: writer,
            shared_connection: true,
            _memory_anchor: None,
            resource_dir: db_path.with_extension("draft-attachments"),
            message_cleanup: tokio::sync::Mutex::new(()),
            contacts_refresh: tokio::sync::Mutex::new(()),
            facets: crate::facet_cache::FacetCache::default(),
        };
        sqlx::raw_sql(
            "CREATE TABLE schema_migrations (
                version    INTEGER PRIMARY KEY,
                name       TEXT NOT NULL,
                applied_at INTEGER NOT NULL
            )",
        )
        .execute(store.writer())
        .await
        .unwrap();

        for migration in super::MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= version)
        {
            store.apply_migration(migration).await.unwrap();
        }

        let latest: (i64,) = sqlx::query_as("SELECT MAX(version) FROM schema_migrations")
            .fetch_one(store.writer())
            .await
            .unwrap();
        assert_eq!(latest.0, version as i64);
        store
    }

    async fn test_table_exists(pool: &sqlx::SqlitePool, table: &str) -> bool {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_schema WHERE type = 'table' AND name = ?")
                .bind(table)
                .fetch_optional(pool)
                .await
                .unwrap();
        row.is_some()
    }

    #[tokio::test]
    async fn opening_malformed_partial_db_errors_instead_of_silently_accepting_it() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("partial.db");
        let url = format!("sqlite:{}", db_path.display());
        let opts = SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();

        sqlx::raw_sql("CREATE TABLE bodies (message_id TEXT PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let result = Store::new(&db_path).await;
        assert!(
            result.is_err(),
            "malformed partial store opened successfully"
        );
        let error = result.err().expect("error checked above");

        assert!(
            error.to_string().contains("bodies.text_plain"),
            "expected missing column error, got {error}"
        );
    }

    #[tokio::test]
    async fn re_running_migrations_is_idempotent() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("idem.db");

        {
            let store = Store::new(&db_path).await.unwrap();
            drop(store);
        }

        let store = Store::new(&db_path).await.unwrap();
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM schema_migrations")
            .fetch_one(store.writer())
            .await
            .unwrap();
        assert_eq!(count.0 as usize, super::MIGRATIONS.len());
    }

    #[tokio::test]
    async fn renewal_migration_upgrades_version_75_without_losing_user_state() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("version-75.db");

        {
            let store = store_at_version(&db_path, 75).await;
            sqlx::query(
                "INSERT INTO archive_workspace (singleton, workspace_id, recovery_generation)
                 VALUES (1, 'existing-workspace', 'generation-before-renewals')",
            )
            .execute(store.writer())
            .await
            .unwrap();

            sqlx::query(
                "INSERT INTO accounts (id, name, email, created_at, updated_at)
                 VALUES ('version-75-account', 'Personal', 'me@example.com', 1, 1)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO draft_send_outcomes
                 (operation_id, draft_id, account_id, reviewed_revision, command_hash,
                  state, provider_message_id, updated_at)
                 VALUES
                 ('accepted-op', 'sent-draft', 'version-75-account', 3, 'accepted-hash',
                  'accepted', 'provider-message-9', 42),
                 ('unknown-op', 'sending-draft', 'version-75-account', 4, 'unknown-hash',
                  'unknown', NULL, 43)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO todos
                 (id, account_id, kind, verb, title, origin, reason, rules_version,
                  dedup_key, created_at, updated_at, scheduled_for, user_edited)
                 VALUES ('manual-renewal', 'version-75-account', 'renewal', 'renew',
                         'Call about renewal', 'manual', 'Created by the user', 1,
                         'manual-renewal-key', 10, 11, 1800000000, 1)",
            )
            .execute(store.writer())
            .await
            .unwrap();

            let latest_version: (i64,) =
                sqlx::query_as("SELECT MAX(version) FROM schema_migrations")
                    .fetch_one(store.writer())
                    .await
                    .unwrap();
            assert_eq!(latest_version.0, 75);
        }

        let store = Store::new(&db_path).await.unwrap();
        let applied: (String,) =
            sqlx::query_as("SELECT name FROM schema_migrations WHERE version = 76")
                .fetch_one(store.writer())
                .await
                .unwrap();
        assert_eq!(applied.0, "record_renewal_cycles");
        assert!(test_table_exists(store.writer(), "record_renewal_cycles").await);
        assert!(test_table_exists(store.writer(), "archive_workspace").await);
        sqlx::query(
            "INSERT INTO record_renewal_cycles (account_id, record_id, dedup_key)
             VALUES ('version-75-account', 'record-1', 'record-renewal|record-1')",
        )
        .execute(store.writer())
        .await
        .unwrap();

        let outcomes: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT operation_id, state, provider_message_id FROM draft_send_outcomes
             ORDER BY operation_id",
        )
        .fetch_all(store.writer())
        .await
        .unwrap();
        assert_eq!(
            outcomes,
            vec![
                (
                    "accepted-op".into(),
                    "accepted".into(),
                    Some("provider-message-9".into()),
                ),
                ("unknown-op".into(), "unknown".into(), None),
            ]
        );

        let manual_todo: (String, String, String, i64, i64) = sqlx::query_as(
            "SELECT title, origin, reason, scheduled_for, user_edited
             FROM todos WHERE id = 'manual-renewal'",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(
            manual_todo,
            (
                "Call about renewal".into(),
                "manual".into(),
                "Created by the user".into(),
                1_800_000_000,
                1,
            )
        );

        drop(store);
        let reopened = Store::new(&db_path).await.unwrap();
        let archived_workspace: (String, String) = sqlx::query_as(
            "SELECT workspace_id, recovery_generation FROM archive_workspace WHERE singleton = 1",
        )
        .fetch_one(reopened.writer())
        .await
        .unwrap();
        assert_eq!(
            archived_workspace,
            (
                "existing-workspace".into(),
                "generation-before-renewals".into(),
            )
        );
        let cycle_key: (String,) = sqlx::query_as(
            "SELECT dedup_key FROM record_renewal_cycles
             WHERE account_id = 'version-75-account' AND record_id = 'record-1'",
        )
        .fetch_one(reopened.writer())
        .await
        .unwrap();
        assert_eq!(cycle_key.0, "record-renewal|record-1");
    }

    #[tokio::test]
    async fn draft_attachment_resources_migration_upgrades_78_and_recovers_partial_79() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("version-78.db");
        let draft_id = mxr_core::DraftId::new();
        let account_id = mxr_core::AccountId::new();
        {
            let store = store_at_version(&db_path, 78).await;
            sqlx::query("INSERT INTO accounts (id,name,email,created_at,updated_at) VALUES (?, 'Fixture','fixture@example.com',1,1)")
                .bind(account_id.as_str()).execute(store.writer()).await.unwrap();
            sqlx::query("INSERT INTO drafts (id,account_id,subject,body_markdown,attachments,created_at,updated_at,revision) VALUES (?,?,'Kept draft','Kept body','[\"/legacy/a.txt\"]',1,2,3)")
                .bind(draft_id.as_str()).bind(account_id.as_str()).execute(store.writer()).await.unwrap();
            sqlx::query("INSERT INTO personal_categories (id,name,normalized_name,created_at,updated_at) VALUES ('kept','Kept','kept',1,1)")
                .execute(store.writer()).await.unwrap();
            sqlx::query("INSERT INTO draft_send_outcomes (operation_id,draft_id,account_id,reviewed_revision,command_hash,state,updated_at) VALUES ('kept-op',?,?,3,'kept-hash','unknown',2)")
                .bind(draft_id.as_str()).bind(account_id.as_str()).execute(store.writer()).await.unwrap();
            store.writer().close().await;
        }
        for partially_applied in [false, true] {
            let store = Store::new(&db_path).await.unwrap();
            let draft = store.get_draft(&draft_id).await.unwrap().unwrap();
            assert_eq!(
                draft.attachments,
                vec![std::path::PathBuf::from("/legacy/a.txt")]
            );
            assert_eq!(draft.managed_attachments, None);
            assert_eq!(draft.revision, Some(3));
            assert_eq!(draft.content.markdown_source(), Some("Kept body"));
            assert!(test_table_exists(store.writer(), "draft_attachment_resources").await);
            let stamps: (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM schema_migrations WHERE version IN (78,79)")
                    .fetch_one(store.writer())
                    .await
                    .unwrap();
            assert_eq!(stamps.0, 2);
            let category: (String,) =
                sqlx::query_as("SELECT name FROM personal_categories WHERE id='kept'")
                    .fetch_one(store.reader())
                    .await
                    .unwrap();
            assert_eq!(category.0, "Kept");
            let outcome: (String, String) = sqlx::query_as(
                "SELECT state,command_hash FROM draft_send_outcomes WHERE operation_id='kept-op'",
            )
            .fetch_one(store.reader())
            .await
            .unwrap();
            assert_eq!(outcome, ("unknown".into(), "kept-hash".into()));
            if !partially_applied {
                sqlx::query("DELETE FROM schema_migrations WHERE version=79")
                    .execute(store.writer())
                    .await
                    .unwrap();
                sqlx::query("DROP TABLE draft_attachment_resources")
                    .execute(store.writer())
                    .await
                    .unwrap();
            }
            store.reader().close().await;
            store.writer().close().await;
        }
    }

    #[tokio::test]
    async fn category_rule_sources_upgrade_actual_version_77_and_legacy_undo() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("c1-77.db");
        let account = crate::test_fixtures::test_account();
        let message = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        let category = mxr_core::CategoryId::new();
        {
            let store = store_at_version(&path, 77).await;
            sqlx::query("INSERT INTO accounts (id, name, email, enabled, created_at, updated_at) VALUES (?, ?, ?, 1, 1, 1)")
                .bind(account.id.as_str())
                .bind(&account.name)
                .bind(&account.email)
                .execute(store.writer())
                .await
                .unwrap();
            sqlx::query("INSERT INTO messages (id, account_id, provider_id, thread_id, from_email, to_addrs, subject, date) VALUES (?, ?, ?, ?, ?, '[]', ?, ?)")
                .bind(message.id.as_str())
                .bind(account.id.as_str())
                .bind(&message.provider_id)
                .bind(message.thread_id.as_str())
                .bind(&message.from.email)
                .bind(&message.subject)
                .bind(message.date.timestamp())
                .execute(store.writer())
                .await
                .unwrap();
            sqlx::query("INSERT INTO personal_categories(id,name,normalized_name,created_at,updated_at) VALUES(?,'Travel','travel',1,1)").bind(category.as_str()).execute(store.writer()).await.unwrap();
            sqlx::query("INSERT INTO message_category_memberships(message_id,category_id,assigned,revision,updated_at) VALUES(?,?,0,2,1)").bind(message.id.as_str()).bind(category.as_str()).execute(store.writer()).await.unwrap();
            let snapshot = serde_json::json!([{"message_id":message.id,"category_id":category,"prior_assigned":true,"after_revision":2}]);
            sqlx::query(
                "INSERT INTO category_membership_undo(id,snapshot,expires_at) VALUES('legacy',?,?)",
            )
            .bind(snapshot.to_string())
            .bind(chrono::Utc::now().timestamp() + 60)
            .execute(store.writer())
            .await
            .unwrap();
        }
        let store = Store::new(&path).await.unwrap();
        let before = store
            .category_membership_versions(
                None,
                std::slice::from_ref(&message.id),
                std::slice::from_ref(&category),
            )
            .await
            .unwrap();
        assert_eq!(before[0].manual_decision, Some(false));
        assert!(!before[0].assigned);
        assert_eq!(
            store.undo_category_membership("legacy").await.unwrap(),
            (1, 0)
        );
        let after = store
            .category_membership_versions(
                None,
                std::slice::from_ref(&message.id),
                std::slice::from_ref(&category),
            )
            .await
            .unwrap();
        assert_eq!(after[0].manual_decision, Some(true));
        assert!(after[0].assigned);
        assert!(store.category_rule_sources().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn categories_migration_upgrades_version_76_without_losing_user_state() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("version-76.db");

        {
            let store = store_at_version(&db_path, 76).await;

            sqlx::query(
                "INSERT INTO archive_workspace (singleton, workspace_id, recovery_generation)
                 VALUES (1, 'kept-workspace', 'kept-generation')",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO accounts (id, name, email, created_at, updated_at)
                 VALUES ('version-76-account', 'Personal', 'me@example.com', 1, 1)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO draft_send_outcomes
                 (operation_id, draft_id, account_id, reviewed_revision, command_hash,
                  state, provider_message_id, updated_at)
                 VALUES ('kept-op', 'kept-draft', 'version-76-account', 3, 'kept-hash',
                         'accepted', 'provider-message-keep', 42)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO todos
                 (id, account_id, kind, verb, title, origin, reason, rules_version,
                  dedup_key, created_at, updated_at, scheduled_for, user_edited)
                 VALUES ('kept-task', 'version-76-account', 'renewal', 'renew',
                         'Keep this task', 'manual', 'User-created task', 1,
                         'kept-task-key', 10, 11, 1800000000, 1)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO record_renewal_cycles (account_id, record_id, dedup_key)
                 VALUES ('version-76-account', 'kept-record', 'kept-cycle-key')",
            )
            .execute(store.writer())
            .await
            .unwrap();

            let latest_version: (i64,) =
                sqlx::query_as("SELECT MAX(version) FROM schema_migrations")
                    .fetch_one(store.writer())
                    .await
                    .unwrap();
            assert_eq!(latest_version.0, 76);
        }

        let store = Store::new(&db_path).await.unwrap();
        let applied: (String,) =
            sqlx::query_as("SELECT name FROM schema_migrations WHERE version = 77")
                .fetch_one(store.writer())
                .await
                .unwrap();
        assert_eq!(applied.0, "personal_categories");
        assert!(test_table_exists(store.writer(), "personal_categories").await);
        assert!(test_table_exists(store.writer(), "message_category_memberships").await);
        assert!(test_table_exists(store.writer(), "category_membership_undo").await);

        let archive: (String, String) = sqlx::query_as(
            "SELECT workspace_id, recovery_generation FROM archive_workspace WHERE singleton = 1",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(archive, ("kept-workspace".into(), "kept-generation".into()));
        let outcome: (String, String) = sqlx::query_as(
            "SELECT operation_id, provider_message_id FROM draft_send_outcomes WHERE operation_id = 'kept-op'",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(outcome, ("kept-op".into(), "provider-message-keep".into()));
        let task: (String, String) =
            sqlx::query_as("SELECT title, dedup_key FROM todos WHERE id = 'kept-task'")
                .fetch_one(store.writer())
                .await
                .unwrap();
        assert_eq!(task, ("Keep this task".into(), "kept-task-key".into()));
        let cycle: (String,) = sqlx::query_as(
            "SELECT dedup_key FROM record_renewal_cycles
             WHERE account_id = 'version-76-account' AND record_id = 'kept-record'",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(cycle.0, "kept-cycle-key");
    }

    #[tokio::test]
    async fn todo_resolution_migration_upgrades_version_77_without_rewriting_tasks() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("version-77.db");

        {
            let store = store_at_version(&db_path, 77).await;
            sqlx::query("INSERT INTO personal_categories (id, name, normalized_name, created_at, updated_at) VALUES ('kept-category', 'Travel', 'travel', 10, 11)")
                .execute(store.writer()).await.unwrap();
            sqlx::query(
                "INSERT INTO accounts (id, name, email, created_at, updated_at)
                 VALUES ('version-77-account', 'Personal', 'me@example.com', 1, 1)",
            )
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO todos
                 (id, account_id, kind, verb, title, origin, reason, rules_version,
                  dedup_key, created_at, updated_at, scheduled_for, user_edited,
                  due_words, field_sources)
                 VALUES ('manual-renewal', 'version-77-account', 'renewal', 'renew',
                         'Call about renewal', 'manual', 'Created by the user', 1,
                         'manual-renewal-key', 10, 11, 1800000000, 1,
                         'before 1 Nov', '{\"due_at\":\"user\"}')",
            )
            .execute(store.writer())
            .await
            .unwrap();
            let version: (i64,) = sqlx::query_as("SELECT MAX(version) FROM schema_migrations")
                .fetch_one(store.writer())
                .await
                .unwrap();
            assert_eq!(version.0, 77);
        }

        let store = Store::new(&db_path).await.unwrap();
        let version: (i64,) = sqlx::query_as(
            "SELECT version FROM schema_migrations WHERE name = 'todo_resolution_suggestions'",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(version.0, 78);
        let category: (String, String) =
            sqlx::query_as("SELECT id, name FROM personal_categories WHERE id = 'kept-category'")
                .fetch_one(store.writer())
                .await
                .unwrap();
        assert_eq!(category, ("kept-category".into(), "Travel".into()));
        assert!(test_table_exists(store.writer(), "todo_resolution_suggestions").await);
        assert!(test_table_exists(store.writer(), "todo_resolution_evidence").await);
        let preserved: (String, String, String, String, i64, i64) = sqlx::query_as(
            "SELECT title, origin, reason, due_words, scheduled_for, user_edited
             FROM todos WHERE id = 'manual-renewal'",
        )
        .fetch_one(store.writer())
        .await
        .unwrap();
        assert_eq!(
            preserved,
            (
                "Call about renewal".into(),
                "manual".into(),
                "Created by the user".into(),
                "before 1 Nov".into(),
                1_800_000_000,
                1,
            )
        );
    }

    #[tokio::test]
    async fn marginalia_migration_upgrades_83_and_85_keeping_highlights_as_made_in_mxr() {
        for from in [83, 85] {
            let temp = tempdir().unwrap();
            let db_path = temp.path().join(format!("version-{from}.db"));
            {
                let store = store_at_version(&db_path, from).await;
                sqlx::query("PRAGMA foreign_keys = OFF")
                    .execute(store.writer())
                    .await
                    .unwrap();
                sqlx::query(
                    "INSERT INTO reading_highlights
                     (id, account_id, message_id, idx, view, quote, note, created_at)
                     VALUES ('h1', 'a', 'm', 0, 'issue', 'kept quote', NULL, 1)",
                )
                .execute(store.writer())
                .await
                .unwrap();
            }

            let store = Store::new(&db_path).await.unwrap();
            let versions: Vec<(i64,)> = sqlx::query_as(
                "SELECT version FROM schema_migrations WHERE version >= 83 ORDER BY version",
            )
            .fetch_all(store.writer())
            .await
            .unwrap();
            assert_eq!(
                versions.iter().map(|v| v.0).collect::<Vec<_>>(),
                (83..=106)
                    .chain([
                        108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122,
                        123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137,
                        138, 139
                    ])
                    .collect::<Vec<_>>(),
                "from {from}"
            );
            assert!(test_table_exists(store.writer(), "reading_marginalia").await);
            let row: (String, String, Option<String>) = sqlx::query_as(
                "SELECT quote, origin, origin_id FROM reading_highlights WHERE id = 'h1'",
            )
            .fetch_one(store.writer())
            .await
            .unwrap();
            assert_eq!(
                row,
                ("kept quote".into(), "mxr".into(), None),
                "from {from}"
            );
        }
    }

    #[tokio::test]
    async fn pre_versioning_db_is_backfilled_into_schema_migrations() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("legacy.db");

        {
            let store = Store::new(&db_path).await.unwrap();
            drop(store);
        }

        {
            let url = format!("sqlite:{}", db_path.display());
            let opts = SqliteConnectOptions::from_str(&url)
                .unwrap()
                .create_if_missing(false);
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(opts)
                .await
                .unwrap();
            sqlx::query("DELETE FROM schema_migrations")
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
        }

        let store = Store::new(&db_path).await.unwrap();
        let rows: Vec<(i64,)> =
            sqlx::query_as("SELECT version FROM schema_migrations ORDER BY version")
                .fetch_all(store.writer())
                .await
                .unwrap();
        assert_eq!(rows.len(), super::MIGRATIONS.len());
    }

    async fn seed_decision_log_migration_034_crash_state(
        db_path: &Path,
        drop_original: bool,
    ) -> (String, String) {
        {
            let store = Store::new(db_path).await.unwrap();
            let account = mxr_core::Account {
                id: mxr_core::AccountId::new(),
                name: "Test".into(),
                email: "me@example.com".into(),
                sync_backend: None,
                send_backend: None,
                enabled: true,
            };
            store.insert_account(&account).await.unwrap();
            sqlx::query(
                r#"INSERT INTO decision_log
                   (id, account_id, thread_id, topic, decision, rationale,
                    evidence_msg_ids, decided_at, extracted_at, source_hash)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
            )
            .bind("decision-1")
            .bind(account.id.as_str())
            .bind(mxr_core::ThreadId::new().as_str())
            .bind("launch")
            .bind("Ship GA")
            .bind("risk accepted")
            .bind("[]")
            .bind(chrono::Utc::now().timestamp())
            .bind(chrono::Utc::now().timestamp())
            .bind("source-v1")
            .execute(store.writer())
            .await
            .unwrap();
        }

        let pool = open_test_writer(db_path).await;
        sqlx::query("DELETE FROM schema_migrations WHERE version = 34")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            r#"DROP TABLE IF EXISTS decision_log_v2;
               CREATE TABLE decision_log_v2 (
                   id                  TEXT PRIMARY KEY,
                   account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                   thread_id           TEXT NOT NULL,
                   topic               TEXT,
                   decision            TEXT NOT NULL,
                   rationale           TEXT,
                   evidence_msg_ids    TEXT NOT NULL,
                   decided_at          INTEGER,
                   extracted_at        INTEGER NOT NULL,
                   source_hash         TEXT NOT NULL
               );
               INSERT OR REPLACE INTO decision_log_v2
                   (id, account_id, thread_id, topic, decision, rationale,
                    evidence_msg_ids, decided_at, extracted_at, source_hash)
               SELECT
                   id, account_id, thread_id, topic, decision, rationale,
                   evidence_msg_ids, decided_at, extracted_at, source_hash
               FROM decision_log;"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        if drop_original {
            sqlx::raw_sql("DROP TABLE decision_log")
                .execute(&pool)
                .await
                .unwrap();
        }
        pool.close().await;
        ("decision-1".into(), "Ship GA".into())
    }

    #[tokio::test]
    async fn migration_034_recovers_when_temp_table_exists_before_schema_stamp() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("decision-log-v2-crash.db");
        let (decision_id, decision) =
            seed_decision_log_migration_034_crash_state(&db_path, false).await;

        let store = Store::new(&db_path)
            .await
            .expect("migration 034 should recover a leftover decision_log_v2 table");

        let row: (String,) = sqlx::query_as("SELECT decision FROM decision_log WHERE id = ?")
            .bind(&decision_id)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(row.0, decision);
        assert!(
            !test_table_exists(store.reader(), "decision_log_v2").await,
            "recovery must clean up the stale temp table"
        );
        assert!(store.is_migration_applied(34).await.unwrap());
    }

    #[tokio::test]
    async fn label_role_migration_fills_system_rows_synced_before_it_from_their_names() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("version-104.db");
        {
            let store = store_at_version(&db_path, 104).await;
            sqlx::query("PRAGMA foreign_keys = OFF")
                .execute(store.writer())
                .await
                .unwrap();
            for (id, name, kind) in [
                ("sent", "SENT", "system"),
                ("draft", "Draft", "system"),
                ("inbox", "inbox", "system"),
                ("folder", "Sent", "folder"),
                ("user", "Sent", "user"),
                ("gesendet", "Gesendete Elemente", "system"),
            ] {
                sqlx::query(
                    "INSERT INTO labels (id, account_id, name, kind, provider_id, unread_count, total_count)
                     VALUES (?, 'a', ?, ?, ?, 0, 0)",
                )
                .bind(id)
                .bind(name)
                .bind(kind)
                .bind(id)
                .execute(store.writer())
                .await
                .unwrap();
            }
            store.writer().close().await;
        }

        let store = Store::new(&db_path).await.unwrap();
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT id, role FROM labels ORDER BY id")
                .fetch_all(store.writer())
                .await
                .unwrap();
        let role = |id: &str| {
            rows.iter()
                .find(|(row_id, _)| row_id == id)
                .and_then(|(_, role)| role.clone())
        };
        assert_eq!(role("sent").as_deref(), Some("sent"));
        assert_eq!(role("draft").as_deref(), Some("drafts"));
        assert_eq!(role("inbox").as_deref(), Some("inbox"));
        assert_eq!(role("folder"), None);
        assert_eq!(role("user"), None);
        assert_eq!(role("gesendet"), None);
    }

    #[tokio::test]
    async fn an_in_memory_store_has_the_schema_migrations_produce() {
        let temp = tempdir().unwrap();
        let migrated = Store::new(&temp.path().join("fresh.db")).await.unwrap();
        let copied = Store::in_memory().await.unwrap();

        assert_eq!(
            schema_of(copied.writer()).await,
            schema_of(migrated.writer()).await
        );
        let versions = "SELECT version FROM schema_migrations ORDER BY version";
        let copied_versions: Vec<(i64,)> = sqlx::query_as(versions)
            .fetch_all(copied.writer())
            .await
            .unwrap();
        let migrated_versions: Vec<(i64,)> = sqlx::query_as(versions)
            .fetch_all(migrated.writer())
            .await
            .unwrap();
        assert_eq!(copied_versions, migrated_versions);
        let (foreign_keys,): (i64,) = sqlx::query_as("PRAGMA foreign_keys")
            .fetch_one(copied.writer())
            .await
            .unwrap();
        assert_eq!(foreign_keys, 1);
    }

    #[tokio::test]
    async fn fresh_store_records_all_migration_versions() {
        let store = Store::in_memory().await.unwrap();
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT version, name FROM schema_migrations ORDER BY version")
                .fetch_all(store.writer())
                .await
                .unwrap();
        assert_eq!(rows.len(), super::MIGRATIONS.len());
        for (i, (version, name)) in rows.iter().enumerate() {
            let expected = &super::MIGRATIONS[i];
            assert_eq!(*version, expected.version as i64);
            assert_eq!(name, expected.name);
        }
    }

    #[tokio::test]
    async fn migration_034_recovers_when_original_was_dropped_before_schema_stamp() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("decision-log-dropped-crash.db");
        let (decision_id, decision) =
            seed_decision_log_migration_034_crash_state(&db_path, true).await;

        let store = Store::new(&db_path)
            .await
            .expect("migration 034 should recover by promoting decision_log_v2");

        let row: (String,) = sqlx::query_as("SELECT decision FROM decision_log WHERE id = ?")
            .bind(&decision_id)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(row.0, decision);
        assert!(
            !test_table_exists(store.reader(), "decision_log_v2").await,
            "recovery must not leave the temp table after promotion"
        );
        assert!(store.is_migration_applied(34).await.unwrap());
    }

    #[tokio::test]
    async fn migration_121_backfills_locations_answered_flags_and_preserves_legacy_imap_ids_on_move(
    ) {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("pre-121.db");
        let pre = store_at_version(&db_path, 120).await;

        let imap_account = crate::test_fixtures::test_account();
        let gmail_account = mxr_core::Account {
            id: mxr_core::AccountId::from_provider_id("gmail", "me@gmail.com"),
            name: "Gmail".to_string(),
            email: "me@gmail.com".to_string(),
            sync_backend: Some(mxr_core::BackendRef {
                provider_kind: mxr_core::ProviderKind::Gmail,
                config_key: "gmail".to_string(),
            }),
            send_backend: None,
            enabled: true,
        };
        pre.insert_account(&imap_account).await.unwrap();
        pre.insert_account(&gmail_account).await.unwrap();

        let inbox_label = mxr_core::Label {
            id: mxr_core::LabelId::from_scoped_provider_id(&imap_account.id, "imap", "INBOX"),
            account_id: imap_account.id.clone(),
            name: "INBOX".to_string(),
            kind: mxr_core::LabelKind::System,
            color: None,
            provider_id: "INBOX".to_string(),
            unread_count: 0,
            total_count: 0,
            role: Some(mxr_core::Role::Inbox),
        };
        let archive_label = mxr_core::Label {
            id: mxr_core::LabelId::from_scoped_provider_id(&imap_account.id, "imap", "ARCHIVE"),
            account_id: imap_account.id.clone(),
            name: "ARCHIVE".to_string(),
            kind: mxr_core::LabelKind::System,
            color: None,
            provider_id: "Archive".to_string(),
            unread_count: 0,
            total_count: 0,
            role: Some(mxr_core::Role::Archive),
        };
        pre.upsert_label(&inbox_label).await.unwrap();
        pre.upsert_label(&archive_label).await.unwrap();

        let legacy_imap_id =
            mxr_core::MessageId::from_scoped_provider_id(&imap_account.id, "imap", "INBOX:42");
        let legacy_thread_id = mxr_core::ThreadId::new();
        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            "INSERT INTO messages
                (id, account_id, provider_id, thread_id, message_id_header, message_id_header_norm,
                 from_email, to_addrs, subject, date, sort_date, flags, snippet, has_attachments,
                 size_bytes, direction, stored_at)
             VALUES (?, ?, 'INBOX:42', ?, '<legacy@example.com>', 'legacy@example.com',
                     'alice@example.com', '[]', 'Legacy IMAP', ?, ?, 1, 'hi', 0, 100, 'inbound', ?)",
        )
        .bind(legacy_imap_id.as_str())
        .bind(imap_account.id.as_str())
        .bind(legacy_thread_id.as_str())
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(pre.writer())
        .await
        .unwrap();
        sqlx::query("INSERT INTO message_labels (message_id, label_id) VALUES (?, ?)")
            .bind(legacy_imap_id.as_str())
            .bind(inbox_label.id.as_str())
            .execute(pre.writer())
            .await
            .unwrap();

        let gmail_parent_id =
            mxr_core::MessageId::from_scoped_provider_id(&gmail_account.id, "gmail", "gm-1");
        let gmail_reply_id =
            mxr_core::MessageId::from_scoped_provider_id(&gmail_account.id, "gmail", "gm-2");
        let gmail_thread_id = mxr_core::ThreadId::new();
        sqlx::query(
            "INSERT INTO messages
                (id, account_id, provider_id, thread_id, message_id_header, message_id_header_norm,
                 from_email, to_addrs, subject, date, sort_date, flags, snippet, has_attachments,
                 size_bytes, direction, stored_at)
             VALUES (?, ?, 'gm-1', ?, '<gm-parent@example.com>', 'gm-parent@example.com',
                     'bob@example.com', '[]', 'Ping', ?, ?, 1, 'ping', 0, 100, 'inbound', ?)",
        )
        .bind(gmail_parent_id.as_str())
        .bind(gmail_account.id.as_str())
        .bind(gmail_thread_id.as_str())
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(pre.writer())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO messages
                (id, account_id, provider_id, thread_id, message_id_header, message_id_header_norm,
                 in_reply_to, in_reply_to_norm, from_email, to_addrs, subject, date, sort_date,
                 flags, snippet, has_attachments, size_bytes, direction, stored_at)
             VALUES (?, ?, 'gm-2', ?, '<gm-reply@gmail.com>', 'gm-reply@gmail.com',
                     '<gm-parent@example.com>', 'gm-parent@example.com',
                     'me@gmail.com', '[]', 'Re: Ping', ?, ?, 9, 'pong', 0, 100, 'outbound', ?)",
        )
        .bind(gmail_reply_id.as_str())
        .bind(gmail_account.id.as_str())
        .bind(gmail_thread_id.as_str())
        .bind(now + 10)
        .bind(now + 10)
        .bind(now + 10)
        .execute(pre.writer())
        .await
        .unwrap();
        pre.writer().close().await;

        let upgraded = Store::new(&db_path).await.unwrap();
        assert!(upgraded.is_migration_applied(121).await.unwrap());

        let gmail_parent = upgraded
            .get_envelope(&gmail_parent_id)
            .await
            .unwrap()
            .unwrap();
        assert!(
            gmail_parent
                .flags
                .contains(mxr_core::MessageFlags::ANSWERED),
            "migration 121 must backfill ANSWERED for replied Gmail mail"
        );
        let pending_reindex = upgraded.list_search_reindex_pending(10).await.unwrap();
        assert!(pending_reindex
            .iter()
            .any(|mark| mark.message_id == gmail_parent_id));

        let new_derived_id = mxr_core::MessageId::from_scoped_provider_id(
            &imap_account.id,
            "imap:msgid",
            "legacy@example.com",
        );
        assert_ne!(new_derived_id, legacy_imap_id);
        let mut moved_env = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(imap_account.id.clone())
            .flags(mxr_core::MessageFlags::READ)
            .build();
        moved_env.id = new_derived_id;
        moved_env.provider_id = "Archive:99".to_string();
        moved_env.thread_id = legacy_thread_id.clone();
        moved_env.message_id_header = Some("<legacy@example.com>".to_string());
        moved_env.from = mxr_core::Address {
            name: None,
            email: "alice@example.com".to_string(),
        };
        moved_env.subject = "Legacy IMAP".to_string();
        moved_env.label_provider_ids = vec!["Archive".to_string()];

        let mut upserts = [crate::SyncUpsert {
            body: mxr_core::MessageBody {
                message_id: moved_env.id.clone(),
                text_plain: Some("hi".to_string()),
                text_html: None,
                attachments: vec![],
                fetched_at: chrono::Utc::now(),
                metadata: Default::default(),
            },
            envelope: moved_env,
            direction: mxr_core::MessageDirection::Inbound,
            label_ids: vec![archive_label.id.clone()],
            arrival: Default::default(),
        }];
        upgraded.apply_sync_upserts(&mut upserts).await.unwrap();
        assert_eq!(
            upserts[0].envelope.id, legacy_imap_id,
            "moving a legacy pre-121 IMAP row must preserve its existing MessageId"
        );

        let deleted = upgraded
            .delete_messages_and_derived(&imap_account.id, &["INBOX:42".to_string()])
            .await
            .unwrap();
        assert!(deleted.message_ids.is_empty());
        assert_eq!(deleted.retained_message_ids, vec![legacy_imap_id.clone()]);

        let final_env = upgraded
            .get_envelope(&legacy_imap_id)
            .await
            .unwrap()
            .expect("legacy IMAP row must remain under its original MessageId");
        assert_eq!(final_env.provider_id, "Archive:99");
        assert_eq!(final_env.label_provider_ids, vec!["Archive".to_string()]);
    }

    #[tokio::test]
    async fn migration_135_clears_unchecked_looks_done_fields() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("legacy.db");
        {
            let store = Store::new(&db_path).await.unwrap();
            let account = mxr_core::Account {
                id: mxr_core::AccountId::new(),
                name: "Test".into(),
                email: "me@example.com".into(),
                sync_backend: None,
                send_backend: None,
                enabled: true,
            };
            store.insert_account(&account).await.unwrap();
            sqlx::query(
                "INSERT INTO todos (
                    id, account_id, kind, verb, title, state, origin, reason,
                    field_sources, user_edited, rules_version, dedup_key,
                    looks_done_reason, created_at, updated_at
                 ) VALUES (
                    't1', ?1, 'promise', 'send', 'Send the Q4 deck', 'open', 'rule',
                    'I will send the Q4 deck', '{}', 0, 3, 'k1',
                    'you wrote to them 14 Oct', 1000, 1000
                 )",
            )
            .bind(account.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();
            sqlx::query("DELETE FROM schema_migrations WHERE version >= 135")
                .execute(store.writer())
                .await
                .unwrap();
        }

        let upgraded = Store::new(&db_path).await.unwrap();
        let row = upgraded.get_todo("t1").await.unwrap().expect("todo exists");
        assert!(row.looks_done_message_id.is_none());
        assert!(row.looks_done_reason.is_none());
    }

    #[tokio::test]
    async fn migration_139_expires_only_open_promises_the_other_person_did_not_make() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("legacy.db");
        {
            let store = Store::new(&db_path).await.unwrap();
            let account = mxr_core::Account {
                id: mxr_core::AccountId::new(),
                name: "Test".into(),
                email: "me@example.com".into(),
                sync_backend: None,
                send_backend: None,
                enabled: true,
            };
            store.insert_account(&account).await.unwrap();
            let mut messages = Vec::new();
            for direction in [
                mxr_core::MessageDirection::Outbound,
                mxr_core::MessageDirection::Inbound,
            ] {
                let mut message = crate::test_fixtures::TestEnvelopeBuilder::new()
                    .account_id(account.id.clone())
                    .build();
                message.provider_id = format!("promise-{direction:?}");
                store
                    .upsert_envelope_with_direction(&message, direction)
                    .await
                    .unwrap();
                messages.push(message);
            }
            for (id, evidence, direction, status) in [
                ("ask_question", &messages[0], "theirs", "open"),
                ("ask_kept", &messages[1], "theirs", "open"),
                ("ask_yours", &messages[0], "yours", "open"),
                ("ask_resolved", &messages[0], "theirs", "resolved"),
            ] {
                sqlx::query(
                    "INSERT INTO contact_commitments
                     (id, account_id, email, thread_id, direction, status, who_owes, what, evidence_msg_id, extracted_at)
                     VALUES (?1, ?2, 'sam@example.com', ?3, ?4, ?5, 'sam@example.com', ?1, ?6, 1)",
                )
                .bind(id)
                .bind(account.id.as_str())
                .bind(evidence.thread_id.as_str())
                .bind(direction)
                .bind(status)
                .bind(evidence.id.as_str())
                .execute(store.writer())
                .await
                .unwrap();
            }
            sqlx::query("DELETE FROM schema_migrations WHERE version >= 139")
                .execute(store.writer())
                .await
                .unwrap();
        }

        let upgraded = Store::new(&db_path).await.unwrap();
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT id, status FROM contact_commitments ORDER BY id")
                .fetch_all(upgraded.reader())
                .await
                .unwrap();
        assert_eq!(
            rows,
            [
                ("ask_kept", "open"),
                ("ask_question", "expired"),
                ("ask_resolved", "resolved"),
                ("ask_yours", "open"),
            ]
            .map(|(id, status)| (id.to_string(), status.to_string()))
        );
    }

    #[tokio::test]
    async fn shrink_memory_propagates_closed_writer_error() {
        let store = Store::in_memory().await.unwrap();
        store.shrink_memory().await.unwrap();
        store.writer.close().await;
        assert!(store.shrink_memory().await.is_err());
    }

    async fn schema_of(pool: &sqlx::SqlitePool) -> Vec<(String, String, Option<String>)> {
        sqlx::query_as(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }
}
