//! Offline bundles are built from allowed logical rows, never source database pages.
use crate::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::AssertSqlSafe;
use sqlx::{sqlite::SqliteConnectOptions, Connection, Row, SqliteConnection};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub type BackupResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub path: String,
    pub length: u64,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format_version: u32,
    pub schema_version: i64,
    pub workspace_id: String,
    pub recovery_generation: String,
    pub files: Vec<BackupFile>,
    pub exclusions: Vec<String>,
}

/// Migration 093's backfill, reading the attached source's event_log. Keep the
/// selection in step with `migrations/093_unsubscribe_receipts.sql`.
const PRE_RECEIPT_BACKFILL: &str = "INSERT OR IGNORE INTO main.unsubscribe_receipts (message_id, account_id, method, sent_at)
SELECT message_id, account_id, 'unknown', timestamp
FROM (
    SELECT e.message_id,
           COALESCE(e.account_id, m.account_id) AS account_id,
           e.timestamp,
           ROW_NUMBER() OVER (PARTITION BY e.message_id ORDER BY e.timestamp ASC, e.id ASC) AS row_rank
    FROM source.event_log e
    INNER JOIN main.messages m ON m.id = e.message_id
    WHERE e.category = 'mutation'
      AND (e.summary LIKE 'Sent unsubscribe request for %'
           OR e.summary LIKE 'Unsubscribed from %')
)
WHERE row_rank = 1";

const TABLES: &[&str] = &[
    "accounts",
    "labels",
    "messages",
    "unsubscribe_receipts",
    "message_labels",
    "message_provider_locations",
    "message_identity_aliases",
    "bodies",
    "message_arrivals",
    "alert_todo_claims",
    "attachments",
    "provider_meta",
    "drafts",
    "snoozed",
    "saved_searches",
    "rules",
    "rule_execution_log",
    "semantic_profiles",
    "message_events",
    "account_addresses",
    "reply_pairs",
    "reply_pair_pending",
    "contacts",
    "mutation_undo_log",
    "message_flags",
    "auto_reminders",
    "snippets",
    "screener_decisions",
    "signatures",
    "signature_defaults",
    "thread_summaries",
    "contact_style",
    "contact_relationship_summary",
    "contact_commitments",
    "user_voice_profile",
    "draft_safety_runs",
    "draft_commitment_candidates",
    "decision_log",
    "relationship_watchlist",
    "context_briefings",
    "decision_log_v2",
    "calendar_invites",
    "calendar_events",
    "message_keywords",
    "deliveries",
    "delivery_dismissals",
    "delivery_messages",
    "sent_draft_receipts",
    "mutation_jobs",
    "scheduled_send_attempts",
    "desk_dismissals",
    "message_pins",
    "history_text_fingerprints",
    "decision_evidence",
    "todos",
    "todo_corrections",
    "asks_projection_outbox",
    "asks_legacy_links",
    "todo_microsoft_exports",
    "todo_runs",
    "mode_views",
    "mode_row_seen",
    "mode_guide_seen",
    "mode_done",
    "person_links",
    "got_it_sends",
    "update_facts",
    "update_sources",
    "reading_items",
    "reading_state",
    "reading_articles",
    "reading_highlights",
    "reading_sources",
    "reading_visit",
    "reading_marginalia",
    "record_groups",
    "records",
    "record_messages",
    "record_fields",
    "record_senders",
    "record_runs",
    "arrivals",
    "initial_syncs",
    "mode_corrections",
    "rule_treatments",
    "mail_assessments",
    "assessment_authority",
    "draft_send_outcomes",
    "archive_workspace",
    "record_renewal_cycles",
    "personal_categories",
    "message_category_memberships",
    "category_membership_undo",
    "todo_resolution_suggestions",
    "todo_resolution_evidence",
    "draft_attachment_resources",
    "rule_category_sources",
    "restore_recovery",
    "restored_draft_holds",
    "restored_intentions",
    "todo_resolution_queue",
    "message_importance",
];

pub fn checked_relative(value: &str) -> BackupResult<PathBuf> {
    let path = Path::new(value);
    if value.is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("Bundle paths must be nonempty relative paths without traversal".into());
    }
    Ok(path.to_path_buf())
}

fn plain_file(path: &Path) -> BackupResult<()> {
    if !path
        .symlink_metadata()
        .map_err(|e| format!("Inspecting file {}: {e}", path.display()))?
        .is_file()
    {
        return Err(format!(
            "Required backup file is missing, symlinked or not regular: {}",
            path.display()
        )
        .into());
    }
    let mut parent = path.parent();
    while let Some(dir) = parent {
        if dir
            .symlink_metadata()
            .map_err(|e| format!("Inspecting parent {}: {e}", dir.display()))?
            .file_type()
            .is_symlink()
        {
            return Err("Backup resource parent must not be a symlink".into());
        }
        parent = dir.parent();
    }
    Ok(())
}

pub(crate) fn file_digest(path: &Path) -> BackupResult<(u64, String)> {
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0_u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut length = 0_u64;
    loop {
        let read = match file.read(&mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        length += read as u64;
    }
    Ok((
        length,
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

pub fn file_metadata(root: &Path, relative: &str) -> BackupResult<BackupFile> {
    let path = root.canonicalize()?.join(checked_relative(relative)?);
    plain_file(&path)?;
    let (length, sha256) = file_digest(&path)?;
    Ok(BackupFile {
        path: relative.to_owned(),
        length,
        sha256,
    })
}

/// `user_activity` as migrations 035 and 036 created it, before 089 widened
/// its sources. Run against a migrated schema, it restores that definition.
pub(crate) const PRE_ASSESSMENT_SCHEMA: &str = include_str!("backup/pre_assessment.sql");

const PRE_SUPERSEDED_ASKS_QUIET_DELETE: &str = "DROP TRIGGER conversation_facet_delete;
CREATE TRIGGER conversation_facet_delete AFTER DELETE ON mail_assessments
BEGIN
    UPDATE conversation_facet_clock SET revision = revision + 1 WHERE id = 1;
    INSERT INTO conversation_view_inputs
    SELECT account_id, thread_id, 1 FROM messages WHERE id = OLD.message_id
        AND EXISTS (SELECT 1 FROM accounts own WHERE own.id = messages.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = revision + 1;
END;";

const PRE_CONTACTS_DIRTY: &str = "DROP TRIGGER contacts_dirty_message_insert;
DROP TRIGGER contacts_dirty_message_update;
DROP TRIGGER contacts_dirty_message_delete;
DROP TRIGGER contacts_dirty_reply_pair_insert;
DROP TRIGGER contacts_dirty_reply_pair_update;
DROP TRIGGER contacts_dirty_reply_pair_delete;
DROP INDEX idx_reply_pairs_contact_refresh;
DROP TABLE contacts_dirty;";

const PRE_ASK_SUMMARY_LLM_VERDICT: &str = "DROP VIEW IF EXISTS ask_view_summary_projection;
CREATE VIEW IF NOT EXISTS ask_view_summary_projection AS
SELECT message_id, account_id, policy_version, input_revision,
    json_object(
        'message_id', message_id,
        'input_fingerprint', input_fingerprint,
        'owner_authored', CASE json_extract(assessment_json, '$.facts.owner_authored')
            WHEN 1 THEN json('true') WHEN 0 THEN json('false') ELSE NULL END,
        'context_token', json_extract(assessment_json, '$.context_token'),
        'answers', json((SELECT json_group_array(json_extract(u.value, '$.answer'))
            FROM json_each(assessment_json, '$.units') u))
    ) AS summary_json
FROM mail_assessments WHERE policy_version LIKE 'asks-%';";

const PRE_LEARNED_CORRECTIONS: &str = "DROP TRIGGER assessment_input_mode_corrections_insert;
DROP TRIGGER assessment_input_mode_corrections_update;
DROP INDEX idx_mode_corrections_learned;
ALTER TABLE mode_corrections DROP COLUMN profile_json;";

const PRE_ASSESSMENT_SENDER_FACTS: &str = "DROP INDEX idx_assessment_sender_unsettled;
ALTER TABLE assessment_sender_inputs DROP COLUMN facts;
ALTER TABLE assessment_sender_inputs DROP COLUMN facts_revision;";

const PRE_SEMANTIC_EMBEDDING_PAGE: &str = "DROP INDEX idx_mail_assessments_second_home;
DROP INDEX idx_messages_unread;
DROP INDEX idx_assessment_sender_revision;
DROP INDEX idx_semantic_embedding_page;
CREATE INDEX idx_semantic_embeddings_profile_id
    ON semantic_embeddings(profile_id);";

const PRE_DRAFT_AUTO_SYNC: &str = "DROP INDEX idx_pending_provider_draft_deletions_account;
DROP TABLE pending_provider_draft_deletions;
ALTER TABLE drafts DROP COLUMN sync_state;
ALTER TABLE drafts DROP COLUMN synced_local_revision;
ALTER TABLE drafts DROP COLUMN synced_content_hash;
ALTER TABLE drafts DROP COLUMN sync_error;
ALTER TABLE drafts DROP COLUMN last_synced_at;
ALTER TABLE drafts DROP COLUMN conflict_remote_revision;
ALTER TABLE drafts DROP COLUMN conflict_remote_draft_json;";

const PRE_IMAP_STABLE_MESSAGE_IDENTITY: &str = "DROP INDEX idx_messages_account_references_only;
DROP INDEX idx_messages_account_in_reply_to_norm;
DROP INDEX idx_message_identity_aliases_message;
DROP TABLE message_identity_aliases;
DROP INDEX idx_message_provider_locations_message;
DROP TABLE message_provider_locations;";

const PRE_SORT_DATE_AND_MSG_ID_NORM: &str = "DROP TRIGGER messages_derived_columns_insert;
DROP TRIGGER messages_derived_columns_update;
DROP TRIGGER messages_au;
CREATE TRIGGER messages_au AFTER UPDATE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, subject, from_email, from_name, snippet)
    VALUES ('delete', old.rowid, old.subject, old.from_email, old.from_name, old.snippet);
    INSERT INTO messages_fts(rowid, subject, from_email, from_name, snippet)
    VALUES (new.rowid, new.subject, new.from_email, new.from_name, new.snippet);
END;
DROP INDEX idx_messages_account_sort_date;
DROP INDEX idx_messages_sort_date;
DROP INDEX idx_messages_thread_sort_date;
DROP INDEX idx_messages_date_id;
DROP INDEX idx_messages_account_msgidhdr_norm;
DROP INDEX idx_messages_sender_history;
CREATE INDEX idx_messages_sender_history
ON messages(account_id, lower(from_email), date DESC, id DESC);
ALTER TABLE messages DROP COLUMN sort_date;
ALTER TABLE messages DROP COLUMN message_id_header_norm;
ALTER TABLE messages DROP COLUMN in_reply_to_norm;";

pub(crate) const PRE_ASSESSMENT_SCOPE_SCHEMA: &str =
    include_str!("backup/pre_assessment_scope.sql");

pub(crate) const PRE_APPROVED_SENDS_SCHEMA: &str = "DROP TRIGGER IF EXISTS approved_send_draft_edited; DROP TABLE IF EXISTS approved_send_attempts; DROP TABLE IF EXISTS approved_sends;";

pub(crate) const LEGACY_ACTIVITY_SCHEMA: &str = concat!(
    "DROP TABLE user_activity;\n",
    include_str!("../migrations/035_user_activity.sql"),
    "\n",
    include_str!("../migrations/036_user_activity_fts.sql"),
);

pub async fn inspect(bundle: &Path) -> BackupResult<BackupManifest> {
    let bundle_path = bundle.canonicalize()?;
    let bundle = bundle_path.as_path();
    plain_file(&bundle.join("manifest.json"))?;
    let manifest: BackupManifest =
        serde_json::from_slice(&std::fs::read(bundle.join("manifest.json"))?)?;
    if manifest.format_version != 1 || !(81..=139).contains(&manifest.schema_version) {
        return Err("Unsupported backup format or schema".into());
    }
    let mut names = BTreeSet::new();
    for expected in &manifest.files {
        if expected.path != "mxr.db"
            && expected.path != "settings.json"
            && !expected.path.starts_with("resources/cache/")
            && !expected.path.starts_with("mxr.draft-attachments/")
        {
            return Err("Unexpected backup payload path".into());
        }
        if !names.insert(expected.path.clone()) {
            return Err("Duplicate bundle path".into());
        }
        let actual = file_metadata(bundle, &expected.path)?;
        if actual.length != expected.length || actual.sha256 != expected.sha256 {
            return Err(format!("Backup file checksum mismatch: {}", expected.path).into());
        }
    }
    fn inventory(root: &Path, dir: &Path, names: &mut BTreeSet<String>) -> BackupResult<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let meta = path.symlink_metadata()?;
            if meta.file_type().is_symlink() {
                return Err("Bundle must not contain symlinks".into());
            }
            if meta.is_dir() {
                inventory(root, &path, names)?;
            } else if meta.is_file() {
                names.insert(path.strip_prefix(root)?.to_string_lossy().into_owned());
            } else {
                return Err("Bundle contains a nonregular file".into());
            }
        }
        Ok(())
    }
    let mut actual_names = BTreeSet::new();
    inventory(bundle, bundle, &mut actual_names)?;
    actual_names.remove("manifest.json");
    if names != actual_names {
        return Err("Bundle file inventory differs from its manifest".into());
    }
    if !names.contains("settings.json") {
        return Err("Backup manifest has no sanitized settings".into());
    }
    if !names.contains("mxr.db") {
        return Err("Backup manifest has no database".into());
    }
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(bundle.join("mxr.db"))
            .read_only(true),
    )
    .await?;
    validate(&mut db).await?;
    let expected = Store::in_memory().await?;
    if manifest.schema_version < 111 {
        sqlx::raw_sql("DROP TABLE message_arrivals; DROP TABLE alert_todo_claims;")
            .execute(expected.writer())
            .await?;
    }
    if (111..115).contains(&manifest.schema_version) {
        sqlx::raw_sql(
            "DROP INDEX idx_message_arrivals_arrived_live; ALTER TABLE message_arrivals DROP COLUMN arrived_live;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 138 {
        sqlx::raw_sql(include_str!(
            "../migrations/114_thread_role_page_upsert.sql"
        ))
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 137 {
        sqlx::raw_sql(
            "DROP TABLE IF EXISTS calendar_events; \
             DROP INDEX IF EXISTS idx_calendar_invites_starts_at_utc; \
             ALTER TABLE calendar_invites DROP COLUMN all_day; \
             ALTER TABLE calendar_invites DROP COLUMN tzid; \
             ALTER TABLE calendar_invites DROP COLUMN ends_at_utc; \
             ALTER TABLE calendar_invites DROP COLUMN starts_at_utc;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 136 {
        sqlx::raw_sql(
            "DROP TRIGGER IF EXISTS assessment_input_deliveries_dismiss_update; \
             DROP TABLE IF EXISTS delivery_dismissals; \
             ALTER TABLE deliveries DROP COLUMN shipment_id; \
             ALTER TABLE deliveries DROP COLUMN eta_event_at; \
             ALTER TABLE deliveries DROP COLUMN stage_event_at;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 133 {
        sqlx::raw_sql("DROP TABLE message_importance;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version == 133 {
        sqlx::raw_sql("ALTER TABLE message_importance DROP COLUMN act_by_at;")
            .execute(expected.writer())
            .await?;
    }
    if (102..132).contains(&manifest.schema_version) {
        sqlx::raw_sql(PRE_ASK_SUMMARY_LLM_VERDICT)
            .execute(expected.writer())
            .await?;
    }
    if (129..131).contains(&manifest.schema_version) {
        sqlx::raw_sql("ALTER TABLE remote_browser_approvals DROP COLUMN approved_by_client_id;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 130 {
        sqlx::raw_sql("ALTER TABLE remote_clients DROP COLUMN allow_admin;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 129 {
        sqlx::raw_sql(
            "DROP TABLE remote_qr_tickets; DROP TABLE remote_browser_approvals; DROP TABLE remote_passkey_sessions; DROP TABLE remote_passkeys;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 128 {
        sqlx::raw_sql(PRE_LEARNED_CORRECTIONS)
            .execute(expected.writer())
            .await?;
    }
    if (97..127).contains(&manifest.schema_version) {
        sqlx::raw_sql(PRE_ASSESSMENT_SENDER_FACTS)
            .execute(expected.writer())
            .await?;
    }
    if matches!(manifest.schema_version, 123..=125) {
        sqlx::raw_sql("DROP INDEX idx_mail_assessments_second_home")
            .execute(expected.writer())
            .await?;
    }
    if matches!(manifest.schema_version, 123 | 124) {
        sqlx::raw_sql("DROP INDEX idx_messages_unread")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version == 123 {
        sqlx::raw_sql("DROP INDEX idx_assessment_sender_revision")
            .execute(expected.writer())
            .await?;
    } else if manifest.schema_version < 123 {
        sqlx::raw_sql(PRE_SEMANTIC_EMBEDDING_PAGE)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 122 {
        sqlx::raw_sql(PRE_DRAFT_AUTO_SYNC)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 121 {
        sqlx::raw_sql(PRE_IMAP_STABLE_MESSAGE_IDENTITY)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 120 {
        sqlx::raw_sql(PRE_SORT_DATE_AND_MSG_ID_NORM)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 119 {
        sqlx::raw_sql(PRE_CONTACTS_DIRTY)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 118 {
        sqlx::raw_sql(PRE_SUPERSEDED_ASKS_QUIET_DELETE)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 117 {
        sqlx::raw_sql("ALTER TABLE deliveries DROP COLUMN closed_from_status;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 116 {
        sqlx::raw_sql(PRE_ASSESSMENT_SCOPE_SCHEMA)
            .execute(expected.writer())
            .await?;
    }
    let bundle_has_thread_role_pages: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = 'thread_role_pages')",
    )
    .fetch_one(&mut db)
    .await?;
    if manifest.schema_version < 112 && !bundle_has_thread_role_pages {
        sqlx::raw_sql(concat!(
            "DROP TRIGGER IF EXISTS thread_role_pages_message_insert; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_message_update; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_message_delete; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_message_flags; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_label_insert; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_label_delete; ",
            "DROP TRIGGER IF EXISTS thread_role_pages_label_role_update; ",
            "DROP TABLE thread_role_pages;",
        ))
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 110 {
        sqlx::raw_sql("DROP TABLE remote_browser_sessions; DROP TABLE remote_browser_codes;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 109 {
        sqlx::raw_sql("ALTER TABLE remote_pairings DROP COLUMN allow_triage; ALTER TABLE remote_pairings DROP COLUMN allow_ai; ALTER TABLE remote_clients DROP COLUMN allow_triage; ALTER TABLE remote_clients DROP COLUMN allow_ai;")
            .execute(expected.writer()).await?;
    }
    if manifest.schema_version < 106 {
        sqlx::query("DROP TABLE mode_row_seen")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 105 {
        sqlx::query("ALTER TABLE labels DROP COLUMN role")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 108 {
        sqlx::raw_sql("DROP INDEX IF EXISTS idx_accounts_identity_tag;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 104 {
        sqlx::raw_sql(include_str!("backup/pre_conversation_summaries.sql"))
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 103 {
        sqlx::raw_sql("DROP INDEX idx_messages_sender_history; DROP TRIGGER outbound_recipients_insert; DROP TRIGGER outbound_recipients_update; DROP VIEW outbound_recipient_projection; DROP TABLE outbound_recipients;")
            .execute(expected.writer()).await?;
    }
    if manifest.schema_version < 102 {
        sqlx::raw_sql("DROP INDEX idx_messages_conversation_inputs; DROP INDEX idx_mail_assessments_home; DROP INDEX idx_mail_assessments_revision; DROP TRIGGER ask_view_summary_insert; DROP TRIGGER ask_view_summary_update; DROP VIEW ask_view_summary_projection; DROP TABLE ask_view_summaries;")
            .execute(expected.writer()).await?;
    }
    if manifest.schema_version < 101 {
        sqlx::raw_sql(PRE_APPROVED_SENDS_SCHEMA)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 100 {
        sqlx::query("DROP TABLE IF EXISTS assessment_authority")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 99 {
        sqlx::raw_sql(
            "DROP TABLE IF EXISTS asks_projection_outbox; DROP TABLE IF EXISTS asks_legacy_links;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 98 {
        sqlx::query("DROP TABLE IF EXISTS todo_corrections")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 97 {
        sqlx::raw_sql(PRE_ASSESSMENT_SCHEMA)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 96 {
        sqlx::raw_sql(
            "ALTER TABLE accounts DROP COLUMN identity_color; ALTER TABLE accounts DROP COLUMN identity_tag;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 95 {
        sqlx::query("ALTER TABLE draft_commitment_candidates DROP COLUMN by_when_source")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 94 {
        sqlx::query("ALTER TABLE contact_commitments DROP COLUMN by_when_source")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 93 {
        sqlx::query("DROP TABLE unsubscribe_receipts")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 92 {
        sqlx::query("DROP INDEX idx_messages_account_thread_date")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 91 {
        sqlx::query("DROP TABLE todo_microsoft_exports")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 90 {
        sqlx::raw_sql(
            "ALTER TABLE assistant_conversations DROP COLUMN summary_through_seq;
             ALTER TABLE assistant_conversations DROP COLUMN summary;
             ALTER TABLE assistant_conversations DROP COLUMN auto_approve;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 89 {
        sqlx::raw_sql(LEGACY_ACTIVITY_SCHEMA)
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 88 {
        sqlx::raw_sql("DROP TABLE assistant_messages; DROP TABLE assistant_conversations;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 87 {
        sqlx::raw_sql("ALTER TABLE reading_highlights DROP COLUMN paragraph_index;")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 86 {
        sqlx::raw_sql(
            "DROP TABLE reading_marginalia; DROP INDEX idx_reading_highlights_origin;
             ALTER TABLE reading_highlights DROP COLUMN origin_id;
             ALTER TABLE reading_highlights DROP COLUMN origin;",
        )
        .execute(expected.writer())
        .await?;
    }
    if (83..85).contains(&manifest.schema_version) {
        sqlx::raw_sql(
            "ALTER TABLE remote_pairings DROP COLUMN allow_send; ALTER TABLE remote_clients DROP COLUMN allow_send;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version < 84 {
        sqlx::query("DROP TABLE remote_pairing_retirements")
            .execute(expected.writer())
            .await?;
    }
    if manifest.schema_version < 83 {
        sqlx::raw_sql(
            "DROP TABLE remote_clients; DROP TABLE remote_pairings; DROP TABLE remote_host;",
        )
        .execute(expected.writer())
        .await?;
    }
    if manifest.schema_version == 81 {
        sqlx::query("DROP TABLE todo_resolution_queue")
            .execute(expected.writer())
            .await?;
    }
    let schema_sql="SELECT type,name,tbl_name,sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name";
    let actual_schema: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as(schema_sql).fetch_all(&mut db).await?;
    let expected_schema: Vec<(String, String, String, Option<String>)> = sqlx::query_as(schema_sql)
        .fetch_all(expected.reader())
        .await?;
    expected.writer().close().await;
    if actual_schema != expected_schema {
        return Err("Unsupported backup schema definition".into());
    }
    if manifest.schema_version >= 83 {
        for table in ["remote_clients", "remote_pairings", "remote_host"] {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(&mut db)
                    .await?;
            if count != 0 {
                return Err("Portable backup contains remote authority".into());
            }
        }
    }
    if manifest.schema_version >= 110 {
        for table in ["remote_browser_codes", "remote_browser_sessions"] {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(&mut db)
                    .await?;
            if count != 0 {
                return Err("Portable backup contains browser authority".into());
            }
        }
    }
    if manifest.schema_version >= 129 {
        for table in [
            "remote_passkeys",
            "remote_passkey_sessions",
            "remote_browser_approvals",
            "remote_qr_tickets",
        ] {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(&mut db)
                    .await?;
            if count != 0 {
                return Err("Portable backup contains passkey authority".into());
            }
        }
    }
    if manifest.schema_version >= 84 {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_pairing_retirements")
            .fetch_one(&mut db)
            .await?;
        if count != 0 {
            return Err("Portable backup contains remote pairing retirements".into());
        }
    }
    super::backup_resources::verify_references(&mut db, &manifest.files).await?;
    let schema: i64 = sqlx::query_scalar("SELECT MAX(version) FROM schema_migrations")
        .fetch_one(&mut db)
        .await?;
    if schema != manifest.schema_version {
        return Err("Backup schema stamp mismatch".into());
    }
    for excluded in [
        "user_activity",
        "saved_activity_filters",
        "draft_safety_overrides",
    ] {
        let count: i64 =
            sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {excluded}")))
                .fetch_one(&mut db)
                .await?;
        if count != 0 {
            return Err("Backup contains excluded private operational state".into());
        }
    }
    if manifest.schema_version >= 88 {
        for excluded in ["assistant_conversations", "assistant_messages"] {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {excluded}")))
                    .fetch_one(&mut db)
                    .await?;
            if count != 0 {
                return Err("Backup contains assistant conversations".into());
            }
        }
    }
    let identity: (String, String) = sqlx::query_as(
        "SELECT workspace_id,recovery_generation FROM archive_workspace WHERE singleton=1",
    )
    .fetch_one(&mut db)
    .await?;
    if manifest.schema_version >= 101 {
        for table in ["approved_sends", "approved_send_attempts"] {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(&mut db)
                    .await?;
            if count != 0 {
                return Err("Portable backup contains runnable send approval state".into());
            }
        }
    }
    if identity
        != (
            manifest.workspace_id.clone(),
            manifest.recovery_generation.clone(),
        )
    {
        return Err("Backup workspace identity mismatch".into());
    }
    db.close().await?;
    Ok(manifest)
}

async fn validate(db: &mut SqliteConnection) -> BackupResult<()> {
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut *db)
        .await?;
    if integrity != "ok" {
        return Err("Backup database integrity check failed".into());
    }
    if !sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&mut *db)
        .await?
        .is_empty()
    {
        return Err("Backup database foreign key check failed".into());
    }
    Ok(())
}

/// The `identity_tag` a copied account keeps: its own tag, unless an older
/// account in the source already holds it, in which case NULL.
const ACCOUNT_TAG_KEEPING_OLDEST_HOLDER: &str = "CASE WHEN \"accounts\".\"identity_tag\" IS NOT NULL AND EXISTS (SELECT 1 FROM source.\"accounts\" AS holder WHERE holder.\"identity_tag\" = \"accounts\".\"identity_tag\" AND (holder.\"created_at\" < \"accounts\".\"created_at\" OR (holder.\"created_at\" = \"accounts\".\"created_at\" AND holder.\"id\" < \"accounts\".\"id\"))) THEN NULL ELSE \"accounts\".\"identity_tag\" END";

/// Caller holds the source's exclusive lease until publication completes.
pub async fn populate(source: &Path, stage: &Path) -> BackupResult<BackupManifest> {
    let source = source.canonicalize()?;
    let source = source.as_path();
    let stage_path = stage.canonicalize()?;
    let stage = stage_path.as_path();
    let scratch = tempfile::tempdir()?;
    let source_db = source.join("mxr.db");
    plain_file(&source_db).map_err(|e| format!("Source database validation: {e}"))?;
    for suffix in ["", "-wal", "-shm"] {
        let from = source.join(format!("mxr.db{suffix}"));
        if from.exists() {
            plain_file(&from)?;
            std::fs::copy(from, scratch.path().join(format!("source.db{suffix}")))?;
        }
    }
    let store = Store::fresh_backup(&stage.join("mxr.db"))
        .await
        .map_err(|e| format!("Fresh backup schema: {e}"))?;
    let mut connection = store.writer().acquire().await?;
    sqlx::query("PRAGMA foreign_keys=OFF")
        .execute(&mut *connection)
        .await?;
    sqlx::query("ATTACH DATABASE ? AS source")
        .bind(scratch.path().join("source.db").to_string_lossy().as_ref())
        .execute(&mut *connection)
        .await?;
    let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM source.schema_migrations")
        .fetch_one(&mut *connection)
        .await?;
    if !(80..=139).contains(&version) {
        return Err("Unsupported source schema; upgrade before backup".into());
    }
    for required in [
        "accounts",
        "messages",
        "drafts",
        "draft_attachment_resources",
        "archive_workspace",
    ] {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM source.sqlite_schema WHERE type='table' AND name=?)",
        )
        .bind(required)
        .fetch_one(&mut *connection)
        .await?;
        if !exists {
            return Err(format!("Incomplete source schema: missing {required}").into());
        }
    }
    for table in TABLES {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM source.sqlite_schema WHERE type='table' AND name=?)",
        )
        .bind(table)
        .fetch_one(&mut *connection)
        .await?;
        if !exists {
            continue;
        }
        let source_columns: BTreeSet<String> = sqlx::query(AssertSqlSafe(format!(
            "PRAGMA source.table_info(\"{table}\")"
        )))
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .map(|r| r.get::<String, _>("name"))
        .collect();
        let columns = sqlx::query(AssertSqlSafe(format!(
            "PRAGMA main.table_info(\"{table}\")"
        )))
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .map(|r| r.get::<String, _>("name"))
        .filter(|name| source_columns.contains(name))
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(",");
        sqlx::query(AssertSqlSafe(format!("DELETE FROM main.\"{table}\"")))
            .execute(&mut *connection)
            .await?;
        let schema: String = sqlx::query_scalar("SELECT sql FROM main.sqlite_schema WHERE name=?")
            .bind(table)
            .fetch_one(&mut *connection)
            .await?;
        let rowid = if schema.to_ascii_uppercase().contains("WITHOUT ROWID") {
            ""
        } else {
            "rowid,"
        };
        let select_columns = if *table == "accounts"
            && source_columns.contains("identity_tag")
            && source_columns.contains("created_at")
        {
            columns
                .split(',')
                .map(|column| {
                    if column == "\"identity_tag\"" {
                        ACCOUNT_TAG_KEEPING_OLDEST_HOLDER
                    } else {
                        column
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        } else {
            columns.clone()
        };
        sqlx::query(AssertSqlSafe(format!("INSERT INTO main.\"{table}\" ({rowid}{columns}) SELECT {rowid}{select_columns} FROM source.\"{table}\""))).execute(&mut *connection).await.map_err(|e|format!("Copying durable table {table}: {e}"))?;
    }
    sqlx::query(
        "INSERT INTO main.contacts_dirty (account_id, email)
         SELECT account_id, email FROM main.contacts
         EXCEPT SELECT account_id, email FROM main.contacts_dirty",
    )
    .execute(&mut *connection)
    .await
    .map_err(|e| format!("Queuing copied contacts: {e}"))?;
    let receipts_in_source: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM source.sqlite_schema WHERE type='table' AND name='unsubscribe_receipts')",
    )
    .fetch_one(&mut *connection)
    .await?;
    if !receipts_in_source {
        sqlx::query("DELETE FROM main.unsubscribe_receipts")
            .execute(&mut *connection)
            .await?;
        sqlx::query(PRE_RECEIPT_BACKFILL)
            .execute(&mut *connection)
            .await
            .map_err(|e| format!("Backfilling unsubscribe receipts: {e}"))?;
    }
    sqlx::query("DETACH DATABASE source")
        .execute(&mut *connection)
        .await?;
    if version < 94 {
        sqlx::raw_sql(crate::commitment_date_source::BACKFILL_BY_WHEN_SOURCE_SQL)
            .execute(&mut *connection)
            .await?;
    }
    if version < 95 {
        sqlx::raw_sql(crate::commitment_date_source::BACKFILL_DRAFT_CANDIDATE_SOURCE_SQL)
            .execute(&mut *connection)
            .await?;
    }
    if version < 115 {
        sqlx::raw_sql(include_str!(
            "../migrations/115_message_arrivals_arrived_live.sql"
        ))
        .execute(&mut *connection)
        .await?;
    }
    if version < 121 {
        sqlx::raw_sql(include_str!(
            "../migrations/121_imap_stable_message_identity.sql"
        ))
        .execute(&mut *connection)
        .await?;
    }
    if version < 122 {
        sqlx::raw_sql(include_str!("../migrations/122_draft_auto_sync.sql"))
            .execute(&mut *connection)
            .await?;
    }
    sqlx::query("PRAGMA foreign_keys=ON")
        .execute(&mut *connection)
        .await?;
    drop(connection);
    if version < 105 {
        store
            .backfill_label_roles_from_names()
            .await
            .map_err(|e| format!("Backfilling label roles: {e}"))?;
    }
    let (workspace_id, recovery_generation) = store.archive_workspace().await?;
    let mut files = super::backup_resources::copy_resources(&store, source, stage)
        .await
        .map_err(|e| format!("Referenced resource inventory: {e}"))?;
    let mut connection = store.writer().acquire().await?;
    validate(&mut connection).await?;
    let stage_schema: i64 = sqlx::query_scalar("SELECT MAX(version) FROM schema_migrations")
        .fetch_one(&mut *connection)
        .await?;
    drop(connection);
    store.writer().close().await;
    files
        .push(file_metadata(stage, "mxr.db").map_err(|e| format!("Sanitized database file: {e}"))?);
    Ok(BackupManifest { format_version:1, schema_version: stage_schema, workspace_id,recovery_generation,files,
        exclusions: vec!["activity and activity FTS/shadows/filters; safety override tokens".into(),"remote pairing/registration/host authority, credentials, auth files, logs, models, derived indexes, source WAL/SHM and runtime bookkeeping".into(),"assistant conversations (chat history that quotes mail; local only)".into(),"runnable send approvals, their frozen snapshots and operational attempt history; retained send outcomes and canonical drafts are preserved".into()] })
}

/// Retire runnable state before any restored Store or daemon can open it.
pub async fn retire_restored(db_path: &Path) -> BackupResult<()> {
    let mut db =
        SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(db_path)).await?;
    let mut tx = db.begin().await?;
    let remote_tables: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='remote_host')")
            .fetch_one(&mut *tx)
            .await?;
    if remote_tables {
        for table in [
            "remote_qr_tickets",
            "remote_browser_approvals",
            "remote_passkey_sessions",
            "remote_passkeys",
            "remote_browser_codes",
            "remote_browser_sessions",
        ] {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
            )
            .bind(table)
            .fetch_one(&mut *tx)
            .await?;
            if exists {
                sqlx::query(AssertSqlSafe(format!("DELETE FROM {table}")))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        let retirement_table: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='remote_pairing_retirements')",
        )
        .fetch_one(&mut *tx)
        .await?;
        let sql = if retirement_table {
            "DELETE FROM remote_pairing_retirements; DELETE FROM remote_clients; DELETE FROM remote_pairings; DELETE FROM remote_host;"
        } else {
            "DELETE FROM remote_clients; DELETE FROM remote_pairings; DELETE FROM remote_host;"
        };
        sqlx::raw_sql(sql).execute(&mut *tx).await?;
    }
    let approved_sends: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='approved_sends')",
    )
    .fetch_one(&mut *tx)
    .await?;
    if approved_sends {
        sqlx::query("UPDATE approved_sends SET status='failed',retry_at=NULL,reason='workspace_restored',updated_at=unixepoch() WHERE status IN ('waiting','submitting','unknown')").execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO restore_recovery VALUES(1,1,0) ON CONFLICT(singleton) DO UPDATE SET pending=1,source_owner_stopped=0").execute(&mut *tx).await?;
    sqlx::query("UPDATE archive_workspace SET recovery_generation=? WHERE singleton=1")
        .bind(uuid::Uuid::now_v7().to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO restored_draft_holds SELECT id,account_id,revision,subject,NULL FROM drafts WHERE 1 ON CONFLICT(draft_id) DO NOTHING").execute(&mut *tx).await?;
    for (table, key, kind, account, state, selection) in [
        (
            "drafts",
            "id",
            "scheduled-send",
            "account_id",
            "'scheduled'",
            "send_at IS NOT NULL",
        ),
        (
            "mutation_jobs",
            "job_id",
            "mutation-job",
            "NULL",
            "status",
            "1",
        ),
        (
            "snoozed",
            "message_id",
            "snooze",
            "account_id",
            "'pending'",
            "1",
        ),
        (
            "auto_reminders",
            "sent_message_id",
            "auto-reminder",
            "account_id",
            "'pending'",
            "triggered_at IS NULL AND cancelled_at IS NULL",
        ),
        (
            "drafts",
            "id",
            "provider-draft-link",
            "account_id",
            "'detached'",
            "provider_draft_id IS NOT NULL",
        ),
        (
            "drafts",
            "id",
            "draft-send-state",
            "account_id",
            "status",
            "status != 'draft'",
        ),
        ("rules", "id", "rule", "NULL", "'enabled'", "enabled=1"),
        (
            "message_flags",
            "message_id",
            "reply-later-timer",
            "NULL",
            "'pending'",
            "reply_later_due_at IS NOT NULL AND reply_later_returned_at IS NULL",
        ),
    ] {
        let rows = sqlx::query(AssertSqlSafe(format!("SELECT {key} AS original_id,{account} AS account_id,{state} AS original_state FROM {table} WHERE {selection}"))).fetch_all(&mut *tx).await?;
        for row in rows {
            let id: String = row.get("original_id");
            let columns = sqlx::query(AssertSqlSafe(format!("PRAGMA table_info({table})")))
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .map(|r| r.get::<String, _>("name"))
                .collect::<Vec<_>>();
            let fields = columns
                .iter()
                .map(|c| format!("'{c}',\"{c}\""))
                .collect::<Vec<_>>()
                .join(",");
            let payload: String = sqlx::query_scalar(AssertSqlSafe(format!(
                "SELECT json_object({fields}) FROM {table} WHERE {key}=?"
            )))
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
            let outcome_reference = if kind == "scheduled-send" {
                let schedule: serde_json::Value = serde_json::from_str(&payload)?;
                Some(format!(
                    "scheduled:{id}:{}:{}",
                    schedule["scheduled_send_revision"], schedule["send_at"]
                ))
            } else {
                None
            };
            sqlx::query("INSERT OR IGNORE INTO restored_intentions VALUES(?,?,?,?,?,?)")
                .bind(&id)
                .bind(kind)
                .bind(row.get::<Option<String>, _>("account_id"))
                .bind(row.get::<String, _>("original_state"))
                .bind(outcome_reference)
                .bind(payload)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("INSERT OR IGNORE INTO restored_intentions SELECT draft_id,'previous-preparation',account_id,'retired',prepared_draft_id,json_object('prepared_draft_id',prepared_draft_id) FROM restored_draft_holds WHERE prepared_draft_id IS NOT NULL").execute(&mut *tx).await?;
    let has_pending_deletions: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='pending_provider_draft_deletions')",
    )
    .fetch_one(&mut *tx)
    .await?;
    if has_pending_deletions {
        sqlx::query("DELETE FROM pending_provider_draft_deletions")
            .execute(&mut *tx)
            .await?;
    }
    let has_sync_state: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('drafts') WHERE name='sync_state')",
    )
    .fetch_one(&mut *tx)
    .await?;
    let retire_sql = if has_sync_state {
        "UPDATE restored_draft_holds SET prepared_draft_id=NULL; UPDATE drafts SET send_at=NULL,scheduled_send_revision=NULL,provider_draft_id=NULL,provider_draft_revision=NULL,sync_state='local_only',synced_local_revision=NULL,synced_content_hash=NULL,sync_error=NULL,last_synced_at=NULL,conflict_remote_revision=NULL,conflict_remote_draft_json=NULL,status='draft'; UPDATE rules SET enabled=0; UPDATE message_flags SET reply_later_due_at=NULL; DELETE FROM snoozed; UPDATE auto_reminders SET cancelled_at=unixepoch() WHERE triggered_at IS NULL AND cancelled_at IS NULL; DELETE FROM mutation_jobs; UPDATE accounts SET enabled=0;"
    } else {
        "UPDATE restored_draft_holds SET prepared_draft_id=NULL; UPDATE drafts SET send_at=NULL,scheduled_send_revision=NULL,provider_draft_id=NULL,provider_draft_revision=NULL,status='draft'; UPDATE rules SET enabled=0; UPDATE message_flags SET reply_later_due_at=NULL; DELETE FROM snoozed; UPDATE auto_reminders SET cancelled_at=unixepoch() WHERE triggered_at IS NULL AND cancelled_at IS NULL; DELETE FROM mutation_jobs; UPDATE accounts SET enabled=0;"
    };
    crate::provider_push::take_back_unsent_on(&mut tx).await?;
    sqlx::raw_sql(retire_sql).execute(&mut *tx).await?;
    tx.commit().await?;
    validate(&mut db).await?;
    db.close().await?;
    Ok(())
}

pub use crate::backup_resources::remap_restored;

#[cfg(test)]
mod tests;
