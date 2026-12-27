use mxr_core::SearchMode;
use mxr_protocol::LlmConfigData;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub(super) struct MailboxQuery {
    #[serde(default = "default_limit")]
    pub(super) limit: u32,
    #[serde(default)]
    pub(super) offset: u32,
    #[serde(default)]
    pub(super) view: MailboxView,
    #[serde(default)]
    pub(super) lens_kind: MailboxLensKind,
    #[serde(default)]
    pub(super) label_id: Option<String>,
    #[serde(default)]
    pub(super) category_id: Option<String>,
    #[serde(default)]
    pub(super) saved_search: Option<String>,
    #[serde(default)]
    pub(super) sender_email: Option<String>,
    /// Scope the mailbox to one account id. Absent means the daemon default
    /// (labels) or all accounts (envelope/thread lists).
    #[serde(default, alias = "account_id")]
    pub(super) account: Option<String>,
    #[serde(default)]
    pub(super) token: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, serde::Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MailboxView {
    #[default]
    Threads,
    Messages,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MailboxLensKind {
    #[default]
    Inbox,
    AllMail,
    /// The Starred mailbox by the starred flag. Used when no account has a
    /// Starred label to name.
    Starred,
    Label,
    Category,
    SavedSearch,
    Subscription,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct MailboxLensRequest {
    pub(super) kind: MailboxLensKind,
    pub(super) label_id: Option<String>,
    pub(super) category_id: Option<String>,
    pub(super) saved_search: Option<String>,
    pub(super) sender_email: Option<String>,
}

impl MailboxQuery {
    pub(super) fn lens(&self) -> MailboxLensRequest {
        MailboxLensRequest {
            kind: self.lens_kind.clone(),
            label_id: self.label_id.clone(),
            category_id: self.category_id.clone(),
            saved_search: self.saved_search.clone(),
            sender_email: self.sender_email.clone(),
        }
    }
}

pub(super) fn default_limit() -> u32 {
    200
}

#[derive(Debug, Deserialize)]
pub(super) struct SearchQuery {
    #[serde(default)]
    pub(super) q: String,
    /// Omitted, the daemon's `[search] max_results` applies to search; triage
    /// and aggregation keep their own default.
    #[serde(default)]
    pub(super) limit: Option<u32>,
    #[serde(default)]
    pub(super) offset: u32,
    #[serde(default)]
    pub(super) mode: Option<SearchMode>,
    #[serde(default)]
    pub(super) scope: Option<String>,
    #[serde(default)]
    pub(super) sort: Option<String>,
    #[serde(default)]
    pub(super) explain: bool,
    #[serde(default)]
    pub(super) verdict: Option<String>,
    #[serde(default)]
    pub(super) group_by: Option<mxr_protocol::SearchAggregationGroupBy>,
    /// Restrict results to one account id; absent searches every account.
    #[serde(default, alias = "account_id")]
    pub(super) account: Option<String>,
    #[serde(default)]
    pub(super) token: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct MessageIdsRequest {
    pub(super) message_ids: Vec<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct StarRequest {
    pub(super) message_ids: Vec<String>,
    pub(super) starred: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ReadRequest {
    pub(super) message_ids: Vec<String>,
    pub(super) read: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum ComposeSessionKindRequest {
    New,
    Reply,
    ReplyAll,
    Forward,
    /// "Reply with comment" path for a calendar invite. Triggers the daemon's
    /// `Request::PrepareInviteResponse` and seeds the draft with the inline
    /// REPLY ICS so the outbound builder emits the correct MIME layout.
    InviteReply,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionStartRequest {
    pub(super) kind: ComposeSessionKindRequest,
    #[serde(default)]
    pub(super) message_id: Option<String>,
    #[serde(default)]
    pub(super) to: Option<String>,
    /// Required when `kind == InviteReply`. One of `accept`, `tentative`,
    /// `decline`. Ignored for other kinds.
    #[serde(default)]
    pub(super) action: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionPathRequest {
    /// Original attachment references whose identity a private recovery refresh must preserve.
    #[serde(default)]
    pub(super) expected_attachments: Option<Vec<String>>,
    #[serde(default)]
    pub(super) expected_revision: Option<i64>,
    pub(super) draft_path: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionRestoreRequest {
    pub(super) draft_id: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionAudienceRequest {
    pub(super) draft_path: String,
    pub(super) draft_id: String,
    pub(super) reply_all: bool,
    pub(super) expected_revision: i64,
    #[serde(default)]
    pub(super) dry_run: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionUpdateRequest {
    /// Explicit canonical persistence retry using a private recovery's observed revision.
    #[serde(default)]
    pub(super) retry_recovery: bool,
    #[serde(default)]
    pub(super) account_id: Option<String>,
    #[serde(default)]
    pub(super) expected_revision: Option<i64>,
    pub(super) draft_path: String,
    pub(super) to: String,
    pub(super) cc: String,
    pub(super) bcc: String,
    pub(super) subject: String,
    pub(super) from: String,
    #[serde(default)]
    pub(super) attach: Vec<String>,
    #[serde(default)]
    pub(super) body: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionSendRequest {
    #[serde(default)]
    pub(super) operation_id: Option<String>,
    #[serde(default)]
    pub(super) expected_revision: Option<i64>,
    pub(super) draft_path: String,
    pub(super) account_id: String,
    /// The stored draft this session was restored from, when it was one — the
    /// same id the client passed to `ComposeSessionRestoreRequest`. Acted on by
    /// the save handler only: with it, saving updates that local draft in
    /// place before any requested provider link/sync.
    #[serde(default)]
    pub(super) draft_id: Option<String>,
    /// Explicit provider-link request. Linked drafts already synchronize when
    /// updated; this flag links a local-only draft to the provider.
    #[serde(default)]
    pub(super) save_to_server: bool,
    /// Token from a prior safety-check report authorizing a send despite
    /// blockers. Forwarded to `SendDraft`; ignored by save/check handlers.
    #[serde(default)]
    pub(super) override_safety_token: Option<String>,
    /// The client holds this send for its undo window. Answer 404 and send
    /// nothing if the hold is gone. Read by the send handler only.
    #[serde(default)]
    pub(super) only_if_held: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionScheduleRequest {
    #[serde(default)]
    pub(super) expected_revision: Option<i64>,
    pub(super) draft_path: String,
    pub(super) account_id: String,
    /// The stored draft this session was restored from, if any. With it the
    /// schedule updates that draft in place; without it a new local draft is
    /// stored.
    #[serde(default)]
    pub(super) draft_id: Option<String>,
    pub(super) send_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ComposeSessionAttachmentRequest {
    pub(super) draft_path: String,
    pub(super) account_id: String,
    pub(super) operation: String,
    pub(super) metadata: Option<mxr_core::DraftAttachment>,
    pub(super) resource_id: Option<mxr_core::DraftAttachmentId>,
    pub(super) offset: Option<u64>,
    pub(super) content_base64: Option<String>,
    pub(super) expected_revision: Option<i64>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ModifyLabelsRequest {
    pub(super) message_ids: Vec<String>,
    #[serde(default)]
    pub(super) add: Vec<String>,
    #[serde(default)]
    pub(super) remove: Vec<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct MoveRequest {
    pub(super) message_ids: Vec<String>,
    pub(super) target_label: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct RouteRequest {
    pub(super) message_ids: Vec<String>,
    pub(super) to_label: String,
    pub(super) from_queue_label: String,
    #[serde(default)]
    pub(super) archive: bool,
    #[serde(default)]
    pub(super) dry_run: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct RuleQuery {
    pub(super) rule: String,
    #[serde(default)]
    pub(super) token: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct DeleteRuleRequest {
    pub(super) rule: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct UpsertRuleRequest {
    pub(super) rule: serde_json::Value,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct UpsertRuleFormRequest {
    pub(super) account_id: Option<mxr_core::AccountId>,
    pub(super) existing_rule: Option<String>,
    pub(super) name: String,
    pub(super) condition: String,
    pub(super) action: String,
    pub(super) priority: i32,
    pub(super) enabled: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct SetDefaultAccountRequest {
    pub(super) key: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct DiscoverAccountRequest {
    pub(super) email: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct InstallCompanionAppRequest {
    pub(super) app: mxr_protocol::CompanionAppIdData,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct StartAuthSessionRequest {
    pub(super) account: mxr_protocol::AccountConfigData,
    #[serde(default)]
    pub(super) reauthorize: bool,
    #[serde(default)]
    pub(super) flow: mxr_protocol::AuthFlowData,
    #[serde(default)]
    pub(super) redirect_port: Option<u16>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct CompleteAuthSessionRequest {
    #[serde(default)]
    pub(super) save_account: bool,
    #[serde(default)]
    pub(super) authorization: Option<mxr_protocol::AuthCodeData>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct AttachmentRequest {
    pub(super) message_id: String,
    pub(super) attachment_id: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct AttachmentChunkRequest {
    pub(super) message_id: String,
    pub(super) attachment_id: String,
    pub(super) offset: u64,
    pub(super) length: u32,
}

#[derive(Debug, Deserialize)]
pub(super) struct AttachmentChunkQuery {
    pub(super) message_id: String,
    pub(super) attachment_id: String,
    pub(super) offset: u64,
    pub(super) length: u32,
    #[serde(default)]
    pub(super) token: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct UnsubscribeRequest {
    pub(super) message_id: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct UnsubscribePurgeRequest {
    pub(super) address: String,
    #[serde(default)]
    pub(super) account_id: Option<String>,
    #[serde(default)]
    pub(super) dry_run: bool,
    #[serde(default)]
    pub(super) archive_on_no_method: bool,
    /// From the dry run: commit exactly that preview.
    #[serde(default)]
    pub(super) preview_token: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct SnoozeRequest {
    pub(super) message_id: String,
    pub(super) until: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct InviteReplyRequest {
    pub(super) message_id: String,
    pub(super) action: mxr_protocol::CalendarInviteActionData,
    #[serde(default)]
    pub(super) dry_run: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct LlmConfigRequest {
    pub(super) enabled: bool,
    pub(super) base_url: String,
    pub(super) model: String,
    #[serde(default)]
    pub(super) compose_model: Option<String>,
    #[serde(default)]
    pub(super) models: Option<Vec<String>>,
    pub(super) api_key_env: String,
    pub(super) context_window: u32,
    pub(super) request_timeout_secs: u64,
    #[serde(default)]
    pub(super) allow_cloud_relationship_data: bool,
    #[serde(default)]
    pub(super) overrides: Option<mxr_protocol::LlmOverridesData>,
}

impl From<LlmConfigRequest> for LlmConfigData {
    fn from(value: LlmConfigRequest) -> Self {
        Self {
            enabled: value.enabled,
            base_url: value.base_url,
            model: value.model,
            compose_model: value.compose_model,
            models: value.models,
            api_key_env: value.api_key_env,
            context_window: value.context_window,
            request_timeout_secs: value.request_timeout_secs,
            allow_cloud_relationship_data: value.allow_cloud_relationship_data,
            overrides: value.overrides,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct CommitUnsubscribePreviewRequest {
    pub(super) address: String,
    #[serde(default)]
    pub(super) account_id: Option<String>,
    pub(super) preview_token: String,
    pub(super) archive: bool,
    #[serde(default)]
    pub(super) archive_on_no_method: bool,
}

/// Rebuild every contact with mail in the window, or count them on a dry run.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct RebuildRelationshipsRequest {
    /// One account; all accounts when absent.
    #[serde(default)]
    pub(super) account_id: Option<String>,
    /// Window in days; 30 when absent.
    #[serde(default)]
    pub(super) since_days: Option<u32>,
    /// Count contacts and model calls without writing or calling the model.
    #[serde(default)]
    pub(super) dry_run: bool,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct RebuildRelationshipsResponse {
    summary: mxr_protocol::RelationshipRebuildSummary,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct ComposeSessionData {
    workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
    #[serde(rename = "preservedRecoveryPath")]
    preserved_recovery_path: Option<String>,
    /// Private recovery destination; automatic saves preserve it without canonical effects.
    #[serde(rename = "recoverySourcePath")]
    recovery_source_path: Option<String>,
    #[serde(rename = "draftPath")]
    draft_path: String,
    #[serde(rename = "draftId")]
    draft_id: Option<String>,
    revision: Option<i64>,
    #[serde(rename = "accountId")]
    account_id: Option<String>,
    #[serde(rename = "rawContent")]
    raw_content: String,
    frontmatter: mxr_compose::frontmatter::ComposeFrontmatter,
    #[serde(rename = "bodyMarkdown")]
    body_markdown: String,
    #[serde(rename = "previewHtml")]
    preview_html: String,
    issues: Vec<super::ComposeIssueView>,
    kind: Option<String>,
    /// Stored intent when reopening a saved draft.
    #[serde(rename = "draftIntent")]
    draft_intent: Option<mxr_core::DraftIntent>,
    #[serde(rename = "editorCommand")]
    editor_command: Option<String>,
    #[serde(rename = "cursorLine")]
    cursor_line: Option<usize>,
}
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct ComposeSessionResponse {
    session: ComposeSessionData,
}
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct SavedDraftResponse {
    ok: bool,
    draft_id: mxr_core::DraftId,
    revision: Option<i64>,
    draft: Option<mxr_core::Draft>,
}
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct DraftConflictDetails {
    expected_revision: Option<i64>,
    current_revision: Option<i64>,
}
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(super) struct AcceptedComposeDraft {
    pub(super) draft_id: mxr_core::DraftId,
    pub(super) revision: i64,
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(super) struct RecoveredComposeSession {
    pub(super) draft_path: String,
    pub(super) draft_id: mxr_core::DraftId,
    pub(super) revision: Option<i64>,
    /// Confirmed recovery paths in submitted attachment order.
    pub(super) attachment_paths: Vec<String>,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct DraftConflictResponse {
    error: String,
    code: String,
    details: Option<DraftConflictDetails>,
    accepted_draft: Option<AcceptedComposeDraft>,
    recovery_session: Option<RecoveredComposeSession>,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct ScheduledComposeResponse {
    ok: bool,
    draft_id: mxr_core::DraftId,
    send_at: chrono::DateTime<chrono::Utc>,
    cleanup_warnings: Vec<String>,
}
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(super) struct DiscardedComposeResponse {
    ok: bool,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ComposeAttachmentOwnerResponse {
    pub(super) draft_id: mxr_core::DraftId,
    pub(super) revision: i64,
}
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ComposeAttachmentChunkResponse {
    pub(super) ok: bool,
}
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ComposeAttachmentUploadResponse {
    pub(super) draft_id: mxr_core::DraftId,
    pub(super) revision: i64,
    pub(super) path: String,
    pub(super) filename: String,
    pub(super) size_bytes: u64,
}
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub(super) enum ComposeAttachmentResponse {
    Begin(ComposeAttachmentOwnerResponse),
    Chunk(ComposeAttachmentChunkResponse),
    Finalize(ComposeAttachmentUploadResponse),
}
#[derive(Deserialize, utoipa::ToSchema)]
pub(super) struct ScheduleStoredDraftRequest {
    pub(super) expected_revision: Option<i64>,
    pub(super) draft_id: String,
    pub(super) send_at: chrono::DateTime<chrono::Utc>,
    /// True only after reviewing the current managed attachment metadata.
    #[serde(default)]
    pub(super) managed_attachments_reviewed: bool,
    /// Holds a send for a client's undo window; kept out of the activity log.
    #[serde(default)]
    pub(super) undo_window: bool,
}
