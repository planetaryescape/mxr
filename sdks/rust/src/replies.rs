//! Answers that carry more than one value.

use crate::types;

#[derive(Debug, Clone)]
pub struct DraftPreview {
    pub requires_save: bool,
    pub draft: types::Draft,
    pub from: types::Address,
    pub workspace: types::ArchiveWorkspaceData,
    pub send_identity: types::SendIdentity,
    pub pending_attachments: Vec<types::DraftAttachment>,
    pub report: types::DraftSafetyReport,
}

#[derive(Debug, Clone)]
pub struct RemoteReady {
    pub accepting_mail: bool,
    pub shutdown_deadline_at: Option<i64>,
    pub boot_id: String,
    pub attachment_transfer_supported: bool,
    pub capabilities: Vec<types::RemoteCapability>,
    pub draft_attachment_upload_supported: bool,
    pub draft_revision_supported: bool,
    pub send_outcome_supported: bool,
    pub protocol_version: u32,
    pub min_protocol_version: Option<u32>,
    pub host_id: String,
    pub workspace: types::ArchiveWorkspaceData,
    pub client_id: String,
}

#[derive(Debug, Clone)]
pub struct EventChanges {
    pub cursor: String,
    pub boot_id: String,
    pub events: Vec<types::SequencedDaemonEvent>,
    pub reset_required: bool,
    pub has_more: bool,
}

#[derive(Debug, Clone)]
pub struct CalendarInviteBackfill {
    pub backfilled: u64,
    pub rehydrated: u64,
}

#[derive(Debug, Clone)]
pub struct CalendarIcs {
    pub ics: String,
    pub filename: String,
}

#[derive(Debug, Clone)]
pub struct CalDavEvents {
    pub events: Vec<types::CalDavEventData>,
    pub connected: bool,
    pub host: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HtmlImageAssets {
    pub message_id: types::MessageId,
    pub assets: Vec<types::HtmlImageAsset>,
}

#[derive(Debug, Clone)]
pub struct Bodies {
    pub bodies: Vec<types::MessageBody>,
    pub failures: Vec<types::BodyFailure>,
}

#[derive(Debug, Clone)]
pub struct Thread {
    pub thread: types::Thread,
    pub messages: Vec<types::Envelope>,
    pub summary: Option<types::ThreadSummaryData>,
}

#[derive(Debug, Clone)]
pub struct CategoryNamePreview {
    pub normalized_name: String,
    pub available: bool,
}

#[derive(Debug, Clone)]
pub struct CategoryMessages {
    pub envelopes: Vec<types::Envelope>,
    pub total: u32,
    pub has_more: bool,
}

#[derive(Debug, Clone)]
pub struct CategoryMembershipApplied {
    pub mutation_id: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone)]
pub struct CategoryDeleted {
    pub category_id: types::CategoryId,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct CategoryMembershipUndone {
    pub restored: u32,
    pub skipped: u32,
}

#[derive(Debug, Clone)]
pub struct SearchResults {
    pub results: Vec<types::SearchResultItem>,
    pub total: u32,
    pub has_more: bool,
    pub next_offset: Option<u32>,
    pub explain: Option<types::SearchExplain>,
    pub limit: Option<u32>,
    pub degraded: Option<types::SearchDegraded>,
}

#[derive(Debug, Clone)]
pub struct SearchAggregation {
    pub query: String,
    pub group_by: types::SearchAggregationGroupBy,
    pub total: u32,
    pub groups: Vec<types::SearchAggregationRow>,
}

#[derive(Debug, Clone)]
pub struct Headers {
    pub headers: Vec<(String, String)>,
    pub auth_results: Option<types::HeaderAuthResults>,
}

#[derive(Debug, Clone)]
pub struct HumanizedText {
    pub text: String,
    pub report: types::HumanizerReportSummaryData,
    pub iterations: u8,
    pub rewrite: Option<types::DraftRewriteProvenanceData>,
}

#[derive(Debug, Clone)]
pub struct ThreadSummary {
    pub text: String,
    pub model: String,
}

#[derive(Debug, Clone)]
pub struct TriageResults {
    pub messages: Vec<types::TriageMessageData>,
    pub total: u32,
    pub has_more: bool,
    pub next_offset: Option<u32>,
    pub llm_calls: u32,
    pub prompt_version: String,
}

#[derive(Debug, Clone)]
pub struct DraftSuggestion {
    pub body: String,
    pub model: String,
    pub voice_match: Option<types::VoiceMatchData>,
    pub humanizer: Option<types::HumanizerReportSummaryData>,
    pub rewrite_iterations: u8,
    pub inferred_register: Option<types::VoiceRegisterData>,
    pub inferred_length: Option<types::DraftLengthHintData>,
    pub context_note: Option<String>,
    pub provenance: Option<types::DraftProvenanceData>,
}

#[derive(Debug, Clone)]
pub struct DraftEval {
    pub cases: Vec<types::DraftEvalCaseData>,
    pub summary: types::DraftEvalSummaryData,
}

#[derive(Debug, Clone)]
pub struct ComposeApplied {
    pub draft_id: types::DraftId,
    pub text_hash: String,
}

#[derive(Debug, Clone)]
pub struct DraftEvalQuick {
    pub cases: Vec<types::DraftEvalQuickCaseData>,
    pub summary: types::DraftEvalQuickSummaryData,
}

#[derive(Debug, Clone)]
pub struct ClassifyEval {
    pub summary: types::ClassifyEvalSummaryData,
    pub mismatches: Vec<types::ClassifyEvalMismatchData>,
}

#[derive(Debug, Clone)]
pub struct AnalyticsRebuildSummary {
    pub directions_reclassified: u32,
    pub list_ids_backfilled: u32,
    pub reply_pairs_resolved: u32,
    pub business_hours_backfilled: u32,
    pub contacts_rows: u32,
}

#[derive(Debug, Clone)]
pub struct AccountAddressChanged {
    pub to_outbound: u32,
    pub to_inbound: u32,
}

#[derive(Debug, Clone)]
pub struct NotificationChimePreview {
    pub event: types::NotificationChimeEventData,
    pub sound: types::NotificationChimeSoundData,
    pub played: bool,
}

#[derive(Debug, Clone)]
pub struct Status {
    pub workspace_owner_supported: bool,
    pub draft_revision_supported: bool,
    pub send_outcome_supported: bool,
    pub archive_recovery_supported: bool,
    pub recovery_supported: bool,
    pub recovery: Option<types::RecoveryStatusData>,
    pub attachment_transfer_supported: bool,
    pub draft_attachment_upload_supported: bool,
    pub uptime_secs: u64,
    pub accounts: Vec<String>,
    pub total_messages: u32,
    pub daemon_pid: Option<u32>,
    pub sync_statuses: Vec<types::AccountSyncStatus>,
    pub protocol_version: u32,
    pub daemon_version: Option<String>,
    pub daemon_build_id: Option<String>,
    pub repair_required: bool,
    pub semantic_runtime: Option<types::SemanticRuntimeMetrics>,
    pub feature_health: Option<types::FeatureHealthReport>,
    pub degraded: bool,
}

#[derive(Debug, Clone)]
pub struct DaemonIdentity {
    pub protocol_version: u32,
    pub daemon_version: String,
    pub daemon_build_id: String,
    pub daemon_pid: u32,
}

#[derive(Debug, Clone)]
pub struct SendReceipt {
    pub local_message_id: types::MessageId,
    pub provider_message_id: Option<String>,
    pub rfc2822_message_id: String,
}

#[derive(Debug, Clone)]
pub struct SendRecoveryPreview {
    pub outcome: types::DraftSendOutcome,
    pub recoverable: bool,
    pub reason: String,
    pub evidence_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OwedReplies {
    pub rows: Vec<types::OwedReplyRowData>,
    pub people: Option<types::PeopleSplitData>,
}

#[derive(Debug, Clone)]
pub struct DecisionLogRebuildSummary {
    pub extracted: u32,
    pub skipped: u32,
    pub errors: u32,
}

#[derive(Debug, Clone)]
pub struct ActivityEntries {
    pub entries: Vec<types::ActivityEntry>,
    pub next_cursor: Option<types::ActivityCursor>,
}

#[derive(Debug, Clone)]
pub struct ActivityExportResult {
    pub format: types::ActivityExportFormat,
    pub count: i64,
    pub size_bytes: u64,
    pub body: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ActivityAffected {
    pub count: i64,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedTime {
    pub input: String,
    pub resolution: Option<types::natural_time::TimeResolution>,
    pub error: Option<types::natural_time::TimeResolveError>,
}

#[derive(Debug, Clone)]
pub struct Desk {
    pub account_id: Option<types::AccountId>,
    pub owed: types::DeskLaneData,
    pub due: types::DeskLaneData,
    pub waiting: types::DeskLaneData,
    pub people_new: types::DeskLaneData,
    pub people: types::PeopleSplitData,
    pub elsewhere: types::DeskElsewhereData,
    pub last_from_people_at: Option<chrono::DateTime<chrono::Utc>>,
    pub generated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone)]
pub struct DeskThreadsDismissed {
    pub threads: Vec<types::DeskThreadRefData>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct RecordedPromise {
    pub commitment: types::CommitmentData,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct MoveUndone {
    pub correction_id: i64,
    pub copy: String,
}

#[derive(Debug, Clone)]
pub struct ModeDone {
    pub items: Vec<types::ModeDoneOutcomeData>,
    pub dry_run: bool,
    pub mutation_id: Option<String>,
    pub undo_unavailable: bool,
}

#[derive(Debug, Clone)]
pub struct ReadingLater {
    pub items: Vec<types::ReadingLaterOutcomeData>,
    pub dry_run: bool,
    pub later_count: u32,
    pub copy: String,
}

#[derive(Debug, Clone)]
pub struct ReadingEngagement {
    pub item_key: String,
    pub recorded: bool,
    pub finished: bool,
}

#[derive(Debug, Clone)]
pub struct AssistantStepRows {
    pub rows: Vec<types::AssistantReadoutRowData>,
    pub listed: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ReadingHighlights {
    pub highlights: Vec<types::ReadingHighlightData>,
    pub markdown: String,
}

#[derive(Debug, Clone)]
pub struct Place {
    pub place: types::MailPlaceData,
    pub account_id: Option<types::AccountId>,
    pub bundles: Vec<types::PlaceBundleData>,
    pub total_bundles: u32,
    pub total_messages: u32,
    pub generated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone)]
pub struct MessageKind {
    pub assessment: Option<types::assessment::MailAssessment>,
    pub account_id: types::AccountId,
    pub message_id: types::MessageId,
    pub sender_email: String,
    pub mail_kind: types::MailKindData,
}

#[derive(Debug, Clone)]
pub struct SenderKindSet {
    pub account_id: types::AccountId,
    pub sender_email: String,
    pub sender_kind: Option<types::SenderKindData>,
    pub previous: Option<types::SenderKindData>,
}

#[derive(Debug, Clone)]
pub struct MessagesPinned {
    pub changed: u32,
    pub pinned: bool,
}

#[derive(Debug, Clone)]
pub struct PlaceSwept {
    pub preview: types::SweepPreviewData,
    pub dry_run: bool,
    pub job: Option<types::JobData>,
}

#[derive(Debug, Clone)]
pub struct DeskItemsResolved {
    pub items: Vec<types::DeskDoneOutcomeData>,
    pub dry_run: bool,
    pub mutation_id: Option<String>,
    pub undo_unavailable: bool,
}

#[derive(Debug, Clone)]
pub struct ThreadsDeferred {
    pub items: Vec<types::DeferredThreadData>,
    pub until: chrono::DateTime<chrono::Utc>,
    pub dry_run: bool,
    pub mutation_id: Option<String>,
    pub undo_unavailable: bool,
}

/// What answering an invite did: a dry run previews, a real answer sends.
#[derive(Debug, Clone)]
pub enum InviteAnswer {
    Preview(types::CalendarInviteResponsePreview),
    Sent(types::CalendarInviteResponseResult),
}

/// What a send did.
#[derive(Debug, Clone)]
pub enum SendReply {
    /// The provider accepted the message.
    Accepted(SendReceipt),
    /// A tracked state, or none if the daemon has no record. Ask for it again
    /// with the same operation ID before retrying.
    Outcome(Option<types::DraftSendOutcome>),
}

/// What recovering an uncertain send did.
#[derive(Debug, Clone)]
pub enum SendRecovery {
    Preview(SendRecoveryPreview),
    Outcome(Option<types::DraftSendOutcome>),
}

/// What an unsubscribe did.
#[derive(Debug, Clone)]
pub enum UnsubscribeReply {
    Done,
    /// The sender offers only a web page. The user must open it.
    OpenPage {
        url: String,
    },
}

/// What changing a hint did.
#[derive(Debug, Clone)]
pub enum HintReply {
    Guides(Vec<types::ModeGuideData>),
    Seen { hint: String, newly_seen: bool },
}
