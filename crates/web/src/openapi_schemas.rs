use chrono::{DateTime, Utc};
use mxr_core::{
    AccountId, DraftConflictSnapshot, DraftId, DraftSafetyReport, DraftSendOutcome, DraftSyncState,
    Label, MessageId, RecoveryStatusData, SemanticRuntimeMetrics, SemanticStatusSnapshot, ThreadId,
};
use mxr_protocol::{
    AccountOperationResult, AccountSummaryData, AccountSyncStatus, AttachmentFile, AuthSessionData,
    CalendarInviteData, CalendarInviteResponsePreview, CalendarInviteResponseResult, DeliveryData,
    DeliveryScanSummary, DoctorReport, FeatureHealthReport, JobData, LlmConfigData,
    LlmStatusSnapshot, MutationResultData, RuleFormData, ScheduledSendData, SearchAggregationRow,
    SuggestedRecipientData, SyncAccountResult, SyncTarget, UnsubscribePurgeResultData,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct HealthResponse {
    pub status: String,
    pub service: String,
    pub protocol_version: u32,
    pub min_protocol_version: u32,
    pub build_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct LocalTokenResponse {
    pub token: String,
    pub source: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct I18nInviteStrings {
    pub card_title: String,
    pub chip_label_accept: String,
    pub chip_label_tentative: String,
    pub chip_label_decline: String,
    pub state_label_accepted: String,
    pub state_label_tentative: String,
    pub state_label_declined: String,
    pub hint_change_response: String,
    pub hint_comment: String,
    pub banner_cancelled: String,
    pub banner_publish: String,
    pub banner_parse_warning: String,
    pub banner_updated: String,
    pub banner_counter: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct I18nStatusStrings {
    pub invite_pending_accept: String,
    pub invite_pending_tentative: String,
    pub invite_pending_decline: String,
    pub invite_cancelled: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct I18nBundleResponse {
    pub code: String,
    pub invite: I18nInviteStrings,
    pub status: I18nStatusStrings,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct OkResponse {
    pub ok: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct MutationAckResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<MutationResultData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct PongResponse {
    pub pong: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ShutdownResponse {
    pub shutdown: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct AdminStatusResponse {
    pub workspace_owner_supported: bool,
    pub draft_revision_supported: bool,
    pub send_outcome_supported: bool,
    pub archive_recovery_supported: bool,
    pub recovery_supported: bool,
    pub recovery: Option<RecoveryStatusData>,
    pub attachment_transfer_supported: bool,
    pub draft_attachment_upload_supported: bool,
    pub uptime_secs: u64,
    pub accounts: Vec<String>,
    pub total_messages: u32,
    pub daemon_pid: Option<u32>,
    pub sync_statuses: Vec<AccountSyncStatus>,
    pub protocol_version: u32,
    pub daemon_version: Option<String>,
    pub daemon_build_id: Option<String>,
    pub repair_required: bool,
    pub semantic_runtime: Option<SemanticRuntimeMetrics>,
    pub feature_health: Option<FeatureHealthReport>,
    pub degraded: bool,
    pub instance: String,
    pub is_demo: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct ShellHeaderView {
    pub account_label: String,
    pub sync_label: String,
    pub status_message: String,
    pub command_hint: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct SidebarLensView {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_search: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct SidebarItemView {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub unread: u32,
    pub total: u32,
    pub active: bool,
    pub lens: SidebarLensView,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SidebarSectionView {
    pub id: String,
    pub title: String,
    pub items: Vec<SidebarItemView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SidebarView {
    pub sections: Vec<SidebarSectionView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ClientShellResponse {
    pub shell: ShellHeaderView,
    pub sidebar: SidebarView,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DiagnosticsResponse {
    pub report: DoctorReport,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ContentResponse {
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DeliveriesResponse {
    pub deliveries: Vec<DeliveryData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DeliveryResponse {
    pub delivery: DeliveryData,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct InvitesResponse {
    pub invites: Vec<CalendarInviteData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DeliveryScanResponse {
    pub summary: DeliveryScanSummary,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SearchGroupsResponse {
    pub query: String,
    pub group_by: String,
    pub total: u32,
    pub groups: Vec<SearchAggregationRow>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DraftSummaryView {
    pub id: DraftId,
    pub account_id: AccountId,
    pub subject: String,
    pub recipients: String,
    pub updated_at: DateTime<Utc>,
    pub updated_at_label: String,
    pub updated_at_full: String,
    pub updated_at_relative: String,
    pub attachment_count: usize,
    pub content_kind: String,
    pub inline_asset_count: usize,
    pub revision: Option<i64>,
    pub send_at: Option<DateTime<Utc>>,
    pub sync_state: DraftSyncState,
    pub provider_draft_id: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub sync_error: Option<String>,
    pub conflict: Option<DraftConflictSnapshot>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct DraftsListResponse {
    pub drafts: Vec<DraftSummaryView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SnoozedSummaryView {
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
    pub wake_at: DateTime<Utc>,
    pub unread: bool,
    pub has_attachments: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SnoozedListResponse {
    pub snoozed: Vec<SnoozedSummaryView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SyncAllResponse {
    pub results: Vec<SyncAccountResult>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SyncPreviewResponse {
    pub targets: Vec<SyncTarget>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SnoozePresetView {
    pub id: String,
    pub name: String,
    pub label: String,
    #[serde(rename = "wakeAt")]
    pub wake_at: DateTime<Utc>,
    pub description: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SnoozePresetsResponse {
    pub presets: Vec<SnoozePresetView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SnoozeResponse {
    pub ok: bool,
    pub wake_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct UnsubscribeResponse {
    pub ok: bool,
    /// The sender's unsubscribe page, for a remote caller to open on its own
    /// device. The host opens the page itself for host-local callers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct UnsubscribePurgeResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<UnsubscribePurgeResultData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unexpected: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct InviteReplyResponse {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<CalendarInviteResponsePreview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CalendarInviteResponseResult>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct AttachmentFileResponse {
    pub file: AttachmentFile,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(crate) enum LabelMutationResponse {
    Label(Label),
    Ack(OkResponse),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(crate) enum SavedSearchMutationResponse {
    SavedSearch(mxr_core::types::SavedSearch),
    Ack(OkResponse),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SubscriptionSummaryView {
    pub account_id: AccountId,
    pub sender_name: Option<String>,
    pub sender_email: String,
    pub message_count: u32,
    pub latest_message_id: MessageId,
    pub latest_thread_id: ThreadId,
    pub latest_subject: String,
    pub latest_snippet: String,
    pub latest_date: DateTime<Utc>,
    pub latest_has_attachments: bool,
    pub unread: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SubscriptionsListResponse {
    pub subscriptions: Vec<SubscriptionSummaryView>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct LlmStatusResponse {
    pub status: LlmStatusSnapshot,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct LlmConfigResponse {
    pub config: LlmConfigData,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct SemanticStatusResponse {
    pub status: SemanticStatusSnapshot,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct RulesListResponse {
    pub rules: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct RuleObjectResponse {
    pub rule: serde_json::Value,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct RuleFormResponse {
    pub form: RuleFormData,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct RuleHistoryResponse {
    pub entries: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct RuleDryRunResponse {
    pub results: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct AccountsListResponse {
    pub accounts: Vec<AccountSummaryData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct AccountOperationResponse {
    pub result: AccountOperationResult,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct AuthSessionResponse {
    pub session: AuthSessionData,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct CollaboratorSuggestionsResponse {
    pub suggestions: Vec<SuggestedRecipientData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ComposeSessionSendResponse {
    pub ok: bool,
    pub operation_id: String,
    pub state: String,
    pub draft_id: DraftId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_warnings: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<DraftSendOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ComposeSafetyReportResponse {
    pub report: DraftSafetyReport,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct ScheduledSendsResponse {
    pub sends: Vec<ScheduledSendData>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[allow(dead_code)]
pub(crate) struct JobStartedResponse {
    pub kind: String,
    pub job: JobData,
    pub job_id: String,
}
