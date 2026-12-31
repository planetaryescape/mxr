#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "unit tests use panic and unwrap to keep fixture failures direct"
    )
)]

/// SQL that holds for a to-do the rules found and the user hasn't made or
/// edited: the rows re-runs may rewrite, the sweep may expire and a mail
/// delete takes with it. `TodoRecord::user_touched` is the Rust side.
/// Pass a table prefix such as `"todos."`, or `""`.
macro_rules! todo_untouched_sql {
    ($prefix:literal) => {
        concat!(
            $prefix,
            "user_edited = 0 AND ",
            $prefix,
            "origin NOT IN ('manual', 'handoff')"
        )
    };
}

/// SQL that is true while an alias's linked row still holds a user decision:
/// `TodoRecord::user_touched`, or a row the user closed. Pass the table alias
/// with its dot, such as `"old."`.
macro_rules! asks_alias_protected_sql {
    ($prefix:literal) => {
        concat!(
            "(",
            $prefix,
            "user_edited != 0 OR ",
            $prefix,
            "origin IN ('manual', 'handoff') OR ",
            $prefix,
            "scheduled_for IS NOT NULL OR ",
            $prefix,
            "state IN ('done', 'dismissed'))"
        )
    };
}

mod account;
mod analytics;
mod approved_sends;
pub use approved_sends::{ApprovedSendFile, SendApproval};
mod arrival_ledger;
mod arrivals;
mod attachment_cache;
pub use attachment_cache::{AttachmentToDownload, CachedAttachment};
mod asks;
mod asks_projection;
mod compaction;
pub use asks_projection::AsksProjection;
mod asks_timezone;
pub use asks_timezone::{AsksOffset, AsksTimezone};
mod asks_commitments;
mod asks_todos;
pub use asks::{asks_context_token, AskFreshness, AskSummary, AsksLlmCandidate, UncertainAsk};
mod facet_cache;
mod importance;
pub use compaction::StoreSpace;
pub use importance::{
    ActiveBreakthrough, ImportanceCandidate, ImportanceLevel, MessageImportance,
    UnaccountedInboxSummary, ACT_BY_LEAD_DAYS, UNDATED_ALERT_DAYS, URGENT_WITHIN_HOURS,
};
mod assessment_authority;
mod assessments;
mod assistant;
mod auto_reminders;
pub mod backup;
mod backup_resources;
mod body;
pub use body::{DeliveryAttachmentToFetch, TodoAttachmentToFetch};
mod calendar;
mod calendar_events;
pub use calendar_events::CalendarEventRecord;
mod categories;
mod category_rules;
mod change_feed;
mod classify_eval;
mod commitment_date_source;
mod commitment_lifecycle;
mod contact_commitments;
pub use commitment_lifecycle::PromiseResolution;
mod contact_relationship_summary;
mod contact_style;
mod contacts;
mod contacts_refresh_handle;
mod context_briefings;
mod conversation_summaries;
pub use conversation_summaries::{
    ConversationHistoryToken, ConversationRevision, ConversationSummary, ConversationSummaryWrite,
};
mod alert_audit;
mod decision_log;
mod deliveries;
mod desk;
mod desk_done;
mod diagnostics;
mod draft;
mod draft_attachments;
mod draft_commitments;
mod draft_recovery;
mod draft_safety;
mod draft_send_outcomes;
mod draft_sync;
pub use draft_sync::{DraftSyncRecord, PendingProviderDraftDeletion};
mod event_log;
mod got_it;
mod history_text;
mod keywords;
mod label;
mod mail_change;
mod mail_names;
mod message;
mod message_arrivals;
mod message_deletion;
mod message_events;
mod message_flags;
mod mode_done;
mod mode_views;
mod mutation_dedup;
mod mutation_jobs;
mod owed_replies;
mod people;
mod places;
mod pool;
mod provider_push;
mod reading;
mod record_renewal_cycles;
mod record_subscriptions;
mod records;
mod recovery;
mod relationship_watchlist;
mod remote_authority;
pub use remote_authority::{
    BrowserApprovalPoll, RemotePairingState, RemoteTarget, RemoteTargetState,
};
mod reply_pairs;
mod rethread;
mod rules;
mod scheduled_sends;
mod screener;
mod search;
mod search_fts_fallback;
mod search_reindex_pending;
mod selection;
mod semantic;
mod send_time;
mod sender_history;
mod sender_profile;
mod signatures;
mod snippets;
mod snooze;
mod sync_cursor;
mod sync_log;
mod sync_runtime_status;
mod sync_upsert;
mod system_mailbox;
#[cfg(test)]
mod test_fixtures;
mod thread;
mod thread_context;
mod thread_preview;
mod thread_summary;
mod todo_corrections;
mod todo_first_run;
mod todo_microsoft;
mod todo_resolution;
mod todo_resolution_queue;
mod todo_rsvp;
mod todos;
mod triage;
mod undo;
mod unsubscribe_receipts;
pub use unsubscribe_receipts::{Claim, PENDING_METHOD as UNSUBSCRIBE_PENDING_METHOD};
mod updates;
mod user_activity;
mod user_voice_profile;
mod voice_samples;
pub mod workspace_lease;
mod wrapped;

pub use account::AccountIdentitySlot;
pub use account::PRIMARY_REMOVAL_REFUSED;
pub use alert_audit::{
    alert_audit_candidates, alert_audit_claims, alert_audit_inbound, AuditCandidate, AuditMail,
};
pub use analytics::AccountDirectionChanges;
pub use arrival_ledger::{
    ArrivalCounts, ArrivalPlacement, ArrivalRow, Correction, NewCorrection, PendingArrival,
};
pub use arrivals::Arrival;
pub use assessments::{assessment_fingerprint, InboxPageEnd, UnsettledSender};
pub use assistant::{AssistantConversationRow, AssistantMessageRow};
pub use auto_reminders::{DeskReminder, ReminderState, ReplyCandidate, TakenTimers};
pub use calendar::CalendarInviteRecord;
pub use categories::{
    normalize_category_name, CategoryMembershipChange, CategoryMembershipVersion,
};
pub use change_feed::ChangeFeed;
pub use classify_eval::{
    EvalAspects, EvalCandidate, EvalProjectedTodo, EvalStoredMessage, EvalTodo,
};
pub use commitment_date_source::{is_actionable_date, ByWhenSource};
pub use contact_commitments::{CommitmentDirection, CommitmentStatus, ContactCommitmentRecord};
pub use contact_relationship_summary::ContactRelationshipSummaryRecord;
pub use contact_style::{ContactStyleRecord, RelationshipMessageSample};
pub use contacts_refresh_handle::ContactsRefreshHandle;
pub use context_briefings::{new_briefing_id, BriefingKind, ContextBriefing};
pub use decision_log::{decision_id, source_hash as decision_source_hash, DecisionLogEntry};
pub use deliveries::{Delivery, DeliveryDismissalProfile, DeliveryItem, DeliveryListFilter};
pub use desk::{DeskContact, DeskDismissal, DeskLatestExchange, DeskMessage, DeskReplyLatency};
pub use desk_done::{DeskDismissalMark, DeskDismissalPrior, DeskDismissalRow};
pub use diagnostics::StoreRecordCounts;
pub use draft::SentDraftReceipt;
pub use draft_commitments::{new_candidate_id, DraftCommitmentCandidate};
pub use draft_safety::{DraftSafetyOverrideRecord, DraftSafetyRunRecord};
pub use event_log::{count_prunable_events, EventLogEntry, EventLogFilter, EventLogRefs};
pub use got_it::{GotItClaim, GotItRecord};
pub use mail_change::{MailChange, MessageChange};
pub use message_arrivals::{PriorSenderHistory, StoredArrival};
pub use message_deletion::{DeletedMessages, MAX_FORGET_ATTEMPTS};
pub use message_flags::{DeskReplyLater, ReplyLaterState};
pub use mode_done::{ModeDoneMark, ModeDonePrior};
pub use owed_replies::OwedReplyRow;
pub use people::{NamedCorrespondent, PersonFacts, PersonLink, PersonMerge};
pub use places::PlaceMessage;
pub use pool::Store;
pub use provider_push::{EarlierPush, ProviderPush, PushEnd, QueuedPush, StuckPushes};
pub use reading::{
    HighlightEdit, MarginaliaHighlightIn, MarginaliaMirror, ReadingArticleRow,
    ReadingEngagementReport, ReadingHighlightRow, ReadingItemRow, ReadingMarginaliaRow,
    ReadingSourcePrefs, ReadingStateRow, ReadingVisitRow, SourceIssue, LOCAL_HIGHLIGHT_ORIGIN,
};
pub use record_subscriptions::SenderMessage;
pub use records::{
    todo_record_dedup_key, todo_record_source_key, ArchiveRecord, RecordDocument, RecordFieldEdit,
    RecordFieldValue, RecordFiled, RecordFiling, RecordGroup, RecordLink, RecordPdfToFetch,
    RecordQuery, RecordRun, RecordSenderRule, RecordSource, SenderIssuer, RECORD_CHECKED_FIELDS,
};
pub use relationship_watchlist::{CadenceDriftRow, RelationshipWatchEntry};
pub use rethread::ThreadingRow;
pub use rules::{
    row_to_rule_json, row_to_rule_log_json, RuleFireStats, RuleLogInput, RuleRecordInput,
    RuleTreatmentInput,
};
pub use scheduled_sends::PendingScheduledSend;
pub use screener::{ScreenerDecision, ScreenerDisposition, ScreenerQueueEntry};
pub use search_fts_fallback::{
    AddressOrWords, FtsClause, FtsColumns, FtsFallbackHit, FtsFallbackPage, FtsFallbackQuery,
};
pub use search_reindex_pending::ReindexMark;
pub use semantic::{SemanticBackfillCursor, SemanticBackfillPage, SemanticIndexRow};
pub use send_time::{SendTimeBucket, SendTimeConfidence, SendTimeRecommendation};
pub use sender_history::{SenderHistory, SENDER_HISTORY_SUBJECTS};
pub use sender_profile::{
    SenderEmailReference, SenderProfile, SenderSummary, SenderUnansweredQuestion,
    SenderWeeklyActivity,
};
pub use signatures::{Signature, SignatureDefault, SignatureKind, SignatureScope};
pub use snippets::Snippet;
pub use sync_log::{count_prunable_sync_logs, SyncLogEntry, SyncStatus};
pub use sync_runtime_status::{SyncRuntimeStatus, SyncRuntimeStatusUpdate};
pub use sync_upsert::SyncUpsert;
pub use todo_first_run::{PromiseForTodo, TodoRun, TodoScanRow};
pub use todo_microsoft::TodoMicrosoftExport;
pub use todo_resolution::{
    todo_resolution_fingerprint, NewTodoResolutionSuggestion, TodoResolutionAction,
    TodoResolutionDates, TodoResolutionSnapshot, TodoResolutionStatus, TodoResolutionSuggestion,
};
pub use todo_resolution_queue::{TodoResolutionInput, TodoResolutionWork};
pub use todos::{TodoCatchup, TodoRecord, TodoState, TodoUpsert};
pub use updates::{SourceLetGo, UpdateFactInput, UpdateFactRow, UpdateSourceRow};
pub use voice_samples::{MyReplySample, MySentSample};

/// Bind parameters per `IN (...)` query. SQLite's default limit is 32,766;
/// this leaves room for the query's other binds and keeps a page-sized id
/// list from silently outgrowing it.
pub(crate) const SQLITE_BIND_CHUNK: usize = 500;

/// `?, ?, ?` for an `IN (...)` list of `count` binds.
pub(crate) fn in_list(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// `?2, ?3, ...`: an `IN (...)` list after a numbered `?1`. SQLite numbers a
/// bare `?` after `?1` as `?2`, but sqlx counts bare ones from 1, so the
/// list must be numbered too.
pub(crate) fn in_list_after_first(count: usize) -> String {
    (2..count + 2)
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// SQL condition that holds when every message id in the JSON array bound
/// at `?param` still exists. Model output cached under it cannot outlive a
/// delete of mail it read: the condition and the write are one statement on
/// the single writer connection, so a delete lands either before (the write
/// is refused) or after (the delete clears what was written).
pub(crate) fn sources_exist_sql(param: u8) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM json_each(?{param}) AS source
                     WHERE source.value NOT IN (SELECT id FROM messages))"
    )
}

/// The JSON array `sources_exist_sql` reads.
pub(crate) fn sources_json(sources: &[mxr_core::MessageId]) -> String {
    serde_json::to_string(
        &sources
            .iter()
            .map(mxr_core::MessageId::as_str)
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".into())
}
pub use mail_names::MailNameTargets;
pub use thread_context::CounterpartyExchange;
pub use thread_preview::ThreadPreviewRecord;
pub use thread_summary::{thread_summary_content_hash, ThreadSummaryRecord};
pub use triage::TriageCacheRecord;
pub use undo::{
    CommitmentPrior, DeskUndo, HighlightPrior, TodoTickPrior, UndoEntry, UndoEntrySnapshot,
    UndoableMutationKind,
};
pub use user_activity::{
    ActivityCursor, ActivityFilter, ActivityInsert, ActivityPage, ActivityRow, SavedActivityFilter,
    Tier,
};
pub use user_voice_profile::{
    UserVoiceMessageSample, UserVoiceProfileRecord, UserVoiceRegisterMode,
};

pub struct SavedSearchUpdate<'a> {
    pub new_name: Option<&'a str>,
    pub query: Option<&'a str>,
    pub search_mode: Option<&'a mxr_core::types::SearchMode>,
    pub sort: Option<&'a mxr_core::types::SortOrder>,
    pub icon: Option<&'a str>,
    pub position: Option<i32>,
}

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::error::Error as StdError;
use std::str::FromStr;
use std::time::Instant;

pub(crate) fn encode_json<T: Serialize>(value: &T) -> Result<String, sqlx::Error> {
    serde_json::to_string(value).map_err(|error| sqlx::Error::Encode(Box::new(error)))
}

pub(crate) fn decode_json<T: DeserializeOwned>(value: &str) -> Result<T, sqlx::Error> {
    serde_json::from_str(value).map_err(sqlx::Error::decode)
}

pub(crate) fn decode_id<T>(value: &str) -> Result<T, sqlx::Error>
where
    T: FromStr,
    T::Err: StdError + Send + Sync + 'static,
{
    value.parse().map_err(sqlx::Error::decode)
}

pub(crate) fn decode_timestamp(value: i64) -> Result<DateTime<Utc>, sqlx::Error> {
    DateTime::from_timestamp(value, 0)
        .ok_or_else(|| sqlx::Error::Protocol(format!("invalid unix timestamp: {value}")))
}

pub(crate) fn decode_optional_timestamp(
    value: Option<i64>,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    value.map(decode_timestamp).transpose()
}

pub(crate) fn trace_query(operation: &'static str, started_at: Instant, row_count: usize) {
    tracing::trace!(
        operation,
        row_count,
        elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
        "store query"
    );
}

pub(crate) fn trace_lookup(operation: &'static str, started_at: Instant, found: bool) {
    tracing::trace!(
        operation,
        found,
        elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
        "store lookup"
    );
}

/// SQL predicate for analytics/story queries that should ignore pure
/// self-addressed messages while still keeping real outbound mail. The
/// surrounding query must alias `messages` as `m`.
pub(crate) const NON_SELF_ADDRESSED_MESSAGE_PREDICATE: &str = r#"NOT (
    EXISTS (
        SELECT 1
        FROM account_addresses self_from
        WHERE LOWER(self_from.email) = LOWER(m.from_email)
    )
    AND EXISTS (
        SELECT 1
        FROM (
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.to_addrs)
            UNION ALL
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.cc_addrs)
            UNION ALL
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.bcc_addrs)
        ) self_recipients
        JOIN account_addresses self_to
          ON LOWER(self_to.email) = LOWER(self_recipients.email)
        WHERE self_recipients.email IS NOT NULL
          AND self_recipients.email != ''
    )
    AND NOT EXISTS (
        SELECT 1
        FROM (
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.to_addrs)
            UNION ALL
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.cc_addrs)
            UNION ALL
            SELECT json_extract(value, '$.email') AS email FROM json_each(m.bcc_addrs)
        ) non_self_recipients
        WHERE non_self_recipients.email IS NOT NULL
          AND non_self_recipients.email != ''
          AND NOT EXISTS (
              SELECT 1
              FROM account_addresses self_addr
              WHERE LOWER(self_addr.email) = LOWER(non_self_recipients.email)
          )
    )
)"#;

#[cfg(test)]
mod history_prune_tests;
#[cfg(test)]
mod tests;

pub use category_rules::RuleCategorySource;
