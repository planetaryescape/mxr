use crate::{
    ArchiveIdentityData, ArchiveOperationData, ArchiveWorkspaceData, JobFailureData, SelectionData,
    SelectionPreviewData,
};
use mxr_core::id::*;
use mxr_core::types::*;
use mxr_core::AccountColor;
use serde::{Deserialize, Serialize};

mod arrivals;
mod assistant;
mod classify;
mod clock;
mod compose_assist;
mod desk;
mod draft_provenance;
mod freshness;
mod inline_images;
mod keymap;
mod llm_routes;
mod messages;
mod mode_guide;
mod modes;
mod now;
mod places;
mod platform;
mod promises;
mod reading;
mod record_subscriptions;
mod records;
mod thread_context;
mod thread_preview;
mod todos;
mod updates;
pub use arrivals::*;
pub use assistant::*;
pub use classify::*;
pub use clock::*;
pub use compose_assist::*;
pub use desk::*;
pub use draft_provenance::*;
pub use freshness::*;
pub use inline_images::*;
pub use keymap::*;
pub use llm_routes::*;
pub use messages::*;
pub use mode_guide::*;
pub use modes::*;
pub use now::*;
pub use places::*;
pub use platform::*;
pub use promises::*;
pub use reading::*;
pub use record_subscriptions::*;
pub use records::*;
pub use thread_context::*;
pub use thread_preview::*;
pub use todos::*;
pub use updates::*;

/// IPC items are grouped conceptually, even though the wire format stays flat.
///
/// The daemon serves reusable truth and workflows, not screen-specific payloads.
/// Provider-specific adaptation happens below this layer in adapter crates.
/// Client-specific shaping and view state belong in clients such as the TUI and web bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum IpcCategory {
    CoreMail,
    MxrPlatform,
    AdminMaintenance,
    ClientSpecific,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DraftSafetyModeData {
    #[default]
    Check,
    Send,
    ScheduledFlush,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DraftSafetyContextData {
    #[serde(default)]
    pub mode: DraftSafetyModeData,
    #[serde(default)]
    pub reply_all: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_message_id: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default = "default_allow_llm")]
    pub allow_llm: bool,
    /// When set, the safety pipeline runs the send-time check
    /// against the recipients and emits a `Severity::Info` issue
    /// if the proposed slot is materially slower than the fastest
    /// historic bucket. `None` = check skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_send_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn default_allow_llm() -> bool {
    true
}

fn default_owed_reply_limit() -> u32 {
    50
}

fn default_desk_lane_limit() -> u32 {
    25
}

fn default_place_limit() -> u32 {
    50
}

fn default_todo_limit() -> u32 {
    200
}

fn default_messages_limit() -> u32 {
    50
}

fn default_arrivals_limit() -> u32 {
    100
}

fn default_corrections_limit() -> u32 {
    50
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !value
}

fn default_true() -> bool {
    true
}

fn default_record_limit() -> u32 {
    200
}

fn default_answer_limit() -> u32 {
    4
}

fn default_answer_list_limit() -> u32 {
    200
}

fn default_place_messages_per_bundle() -> u32 {
    20
}

fn default_archive_ask_limit() -> u32 {
    8
}

fn default_decision_log_limit() -> u32 {
    50
}

fn default_decision_log_since_days() -> u32 {
    180
}

fn default_suggest_recipients_limit() -> u32 {
    5
}

fn default_relationship_rebuild_since_days() -> u32 {
    30
}

fn default_expert_limit() -> u32 {
    5
}

fn default_whois_limit() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LlmStatusSnapshot {
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub configured_model: String,
    pub base_url: Option<String>,
    /// Cache identity for a redacted host endpoint, not an authentication credential.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_key: Option<String>,
    pub api_key_env: Option<String>,
    pub api_key_present: bool,
    pub context_window: u32,
    pub supports_streaming: bool,
    pub request_timeout_secs: u64,
    /// Whether history with a person may go to a cloud model. Clients key
    /// cached model output on it.
    #[serde(default)]
    pub allow_cloud_relationship_data: bool,
    /// Last process-local endpoint outcomes, separated by routed feature.
    /// These contain typed failure classes only, never provider error text.
    #[serde(default)]
    pub observations: Vec<LlmObservationData>,
    /// Each AI feature's model, providers and their health.
    #[serde(default)]
    pub features: Vec<LlmFeatureStatusData>,
    /// Which providers have a key. Presence only, never the key.
    #[serde(default)]
    pub keys: Vec<LlmKeyStatusData>,
    /// The hosted model `[llm.fallback]` names, used while `base_url` is
    /// out. Absent when no fallback is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    /// Why the configured fallback isn't used, e.g. a model mxr can't route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_error: Option<String>,
    /// When the pause on background model calls after repeated endpoint
    /// failures ends; the first background call after it checks the endpoint
    /// before sending mail. Absent while they run. Features on a routed model
    /// or with `[llm.fallback]` are never paused; their routes show their
    /// own health.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_paused_until: Option<chrono::DateTime<chrono::Utc>>,
    /// Background model work runs only on mail that arrived live, never on
    /// mail the initial backfill downloaded; commands you run reach older
    /// mail. False from a daemon older than this rule.
    #[serde(default)]
    pub background_live_only: bool,
    /// Inputs each background job held back because their mail was
    /// backfilled, since the daemon started.
    #[serde(default)]
    pub backfill_held: Vec<LlmBackfillHeldData>,
}

/// How many inputs one background job held back from the model because
/// their mail was backfilled.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LlmBackfillHeldData {
    /// `relationship_summary`, `delivery_extraction` or `todo_resolution`.
    pub job: String,
    /// Distinct contacts, messages or to-do checks held back.
    pub inputs: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LlmObservationStatus {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LlmFailureKindData {
    Unreachable,
    RateLimited,
    Timeout,
    Unauthorized,
    Empty,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LlmObservationData {
    /// `default` is the base provider; other values are feature route names.
    pub feature: String,
    pub status: LlmObservationStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<LlmFailureKindData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ThreadSummaryData {
    pub text: String,
    pub model: String,
    pub generated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TriageVerdictData {
    Action,
    Fyi,
    Routine,
}

impl TriageVerdictData {
    pub const fn token(self) -> &'static str {
        match self {
            Self::Action => "ACTION",
            Self::Fyi => "FYI",
            Self::Routine => "ROUTINE",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TriageMessageData {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub score: f32,
    pub verdict: TriageVerdictData,
    pub verdict_token: String,
    pub verdict_line: String,
    pub reason: String,
    pub model: String,
    pub cached: bool,
    pub generated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LlmConfigData {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose_model: Option<String>,
    #[serde(default)]
    pub models: Option<Vec<String>>,
    pub api_key_env: String,
    pub context_window: u32,
    pub request_timeout_secs: u64,
    #[serde(default)]
    pub allow_cloud_relationship_data: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<LlmOverridesData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct LlmOverridesData {
    pub summarize: Option<LlmOverrideData>,
    pub relationship_summary: Option<LlmOverrideData>,
    pub commitments: Option<LlmOverrideData>,
    #[serde(default)]
    pub asks: Option<LlmOverrideData>,
    pub draft_assist: Option<LlmOverrideData>,
    pub draft_new: Option<LlmOverrideData>,
    pub draft_refine: Option<LlmOverrideData>,
    pub humanize_rewrite: Option<LlmOverrideData>,
    pub answer_coverage: Option<LlmOverrideData>,
    pub archive_ask: Option<LlmOverrideData>,
    pub decision_log: Option<LlmOverrideData>,
    pub briefing: Option<LlmOverrideData>,
    #[serde(default)]
    pub delivery_extraction: Option<LlmOverrideData>,
    #[serde(default)]
    pub assistant: Option<LlmOverrideData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct LlmOverrideData {
    pub enabled: Option<bool>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key_env: Option<String>,
    pub context_window: Option<u32>,
    pub request_timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NotificationChimesData {
    pub enabled: bool,
    pub volume: f32,
    pub new_mail: NotificationChimeSoundData,
    pub sent: NotificationChimeSoundData,
    pub archived: NotificationChimeSoundData,
    pub trashed: NotificationChimeSoundData,
    pub spam: NotificationChimeSoundData,
    pub snoozed: NotificationChimeSoundData,
    pub unsnoozed: NotificationChimeSoundData,
    pub reminder: NotificationChimeSoundData,
    pub error: NotificationChimeSoundData,
}

impl Default for NotificationChimesData {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: 0.35,
            new_mail: NotificationChimeSoundData::Bell,
            sent: NotificationChimeSoundData::Sent,
            archived: NotificationChimeSoundData::Archive,
            trashed: NotificationChimeSoundData::Thud,
            spam: NotificationChimeSoundData::Alert,
            snoozed: NotificationChimeSoundData::Pop,
            unsnoozed: NotificationChimeSoundData::Glass,
            reminder: NotificationChimeSoundData::Bell,
            error: NotificationChimeSoundData::Alert,
        }
    }
}

/// Fields of [`NotificationChimesData`] to change; `None` keeps the current value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct NotificationChimesPatchData {
    pub enabled: Option<bool>,
    pub volume: Option<f32>,
    pub new_mail: Option<NotificationChimeSoundData>,
    pub sent: Option<NotificationChimeSoundData>,
    pub archived: Option<NotificationChimeSoundData>,
    pub trashed: Option<NotificationChimeSoundData>,
    pub spam: Option<NotificationChimeSoundData>,
    pub snoozed: Option<NotificationChimeSoundData>,
    pub unsnoozed: Option<NotificationChimeSoundData>,
    pub reminder: Option<NotificationChimeSoundData>,
    pub error: Option<NotificationChimeSoundData>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NotificationChimeEventData {
    NewMail,
    Sent,
    Archived,
    Trashed,
    Spam,
    Snoozed,
    Unsnoozed,
    Reminder,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NotificationChimeSoundData {
    None,
    Bell,
    Glass,
    Pop,
    Sent,
    Archive,
    Thud,
    Alert,
}

/// Mirror of `mxr_store::Tier`. Three retention buckets used by the
/// activity log: 30 / 90 / 365 days for ephemeral / standard / important.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum ActivityTier {
    Ephemeral,
    Standard,
    Important,
}

impl ActivityTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ephemeral => "ephemeral",
            Self::Standard => "standard",
            Self::Important => "important",
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActivityFilter {
    /// Unix ms inclusive lower bound.
    pub since: Option<i64>,
    /// Unix ms exclusive upper bound.
    pub until: Option<i64>,
    pub account_id: Option<String>,
    /// Empty = any.
    #[serde(default)]
    pub sources: Vec<ClientKind>,
    #[serde(default)]
    pub actions: Vec<String>,
    pub action_prefix: Option<String>,
    pub target_kind: Option<String>,
    pub target_id: Option<String>,
    #[serde(default)]
    pub tiers: Vec<ActivityTier>,
    /// FTS5 expression against `context_json`.
    pub query: Option<String>,
    #[serde(default)]
    pub include_redacted: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActivityCursor {
    pub ts: i64,
    pub id: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ActivityStatGroupBy {
    Action,
    Day,
    Source,
    TargetKind,
    Hour,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum ActivityExportFormat {
    Csv,
    Json,
    Ndjson,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActivityEntry {
    pub id: i64,
    pub ts: i64,
    pub account_id: Option<String>,
    pub source: ClientKind,
    pub action: String,
    pub target_kind: Option<String>,
    pub target_id: Option<String>,
    pub tier: ActivityTier,
    /// Parsed context; clients see structured JSON, not the raw string.
    pub context: Option<serde_json::Value>,
    pub redacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_id: Option<String>,
    /// The mail that the action touched, looked up when the log is read:
    /// "Lease renewal, Sam Okafor" or "Lease renewal, Sam Okafor and 4 more".
    /// Absent when the details were erased or the mail is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActivityStatBucket {
    /// Group key — depends on `group_by`: action token, ISO date, source,
    /// target kind, or hour-of-day string `00`..`23`.
    pub key: String,
    pub count: i64,
}

/// Wire shape of a saved activity filter preset (Phase 8).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SavedActivityFilterEntry {
    pub slug: String,
    pub name: String,
    pub filter: ActivityFilter,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: Option<i64>,
}

/// Cooperative client identity, declared during setup and repeated on each
/// envelope for activity attribution. Missing legacy envelope tags decode as
/// `Cli`; they cannot replace the mandatory `DeclareClient` handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    /// Generic local human client when a more specific surface is not known.
    Human,
    Tui,
    Cli,
    /// Local scripts or shell automation. Legacy clients still default to `Cli`.
    Script,
    Web,
    /// Synthesized internally by the daemon (scheduled prunes, pause markers, etc.).
    Daemon,
    /// Local automation agent using a configured daemon permission profile.
    Agent,
    /// Local Model Context Protocol server/client using a configured daemon permission profile.
    Mcp,
    /// The in-app assistant, run by the daemon for a person who approves
    /// each change it makes. Not governed by an agent profile: the
    /// approval is the gate.
    Assistant,
}

impl ClientKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Tui => "tui",
            Self::Cli => "cli",
            Self::Script => "script",
            Self::Web => "web",
            Self::Daemon => "daemon",
            Self::Agent => "agent",
            Self::Mcp => "mcp",
            Self::Assistant => "assistant",
        }
    }

    pub fn default_for_legacy() -> Self {
        Self::Cli
    }
}

impl Default for ClientKind {
    fn default() -> Self {
        Self::default_for_legacy()
    }
}

/// A client tag that names no [`ClientKind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownClientKind(pub String);

impl std::fmt::Display for UnknownClientKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown activity source '{}'", self.0)
    }
}

impl std::error::Error for UnknownClientKind {}

impl std::str::FromStr for ClientKind {
    type Err = UnknownClientKind;

    /// The inverse of [`Self::as_str`], the tags the activity recorder writes.
    /// The bridge reads filters as text, so this is the one place that decides
    /// which source names are real; a filter can't quietly drop a kind.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "human" => Ok(Self::Human),
            "tui" => Ok(Self::Tui),
            "cli" => Ok(Self::Cli),
            "script" => Ok(Self::Script),
            "web" => Ok(Self::Web),
            "daemon" => Ok(Self::Daemon),
            "agent" => Ok(Self::Agent),
            "mcp" => Ok(Self::Mcp),
            "assistant" => Ok(Self::Assistant),
            other => Err(UnknownClientKind(other.to_owned())),
        }
    }
}

/// One IPC frame: the unit [`crate::IpcCodec`] reads and writes on the
/// daemon socket. `id` is a client-chosen correlation number — the daemon
/// echoes it on the matching [`Response`] so clients can multiplex requests
/// over one connection (events carry the id of the subscription that caused
/// them, or 0 when unsolicited).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IpcMessage {
    /// Owner captured when the command was reviewed, before queueing or reconnecting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_workspace: Option<ArchiveWorkspaceData>,
    pub id: u64,
    /// Originating surface. Missing tags decode as `Cli`; every connection
    /// must first declare its kind explicitly and later tags must match it.
    #[serde(default)]
    pub source: ClientKind,
    pub payload: IpcPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type")]
#[expect(
    clippy::large_enum_variant,
    reason = "IPC envelope keeps request/response/event payloads transparent on the wire"
)]
/// Direction-tagged body of an [`IpcMessage`]: clients send [`Request`]s;
/// the daemon replies with [`Response`]s and pushes [`DaemonEvent`]s.
pub enum IpcPayload {
    Request(Request),
    Response(Response),
    Event(DaemonEvent),
}

/// One bounded page of a conversation, for readers that must not load a
/// 2,000-message thread in one payload. `limit` counts messages; the page
/// ends just before `before` (exclusive) or starts just after `after`
/// (exclusive). `focus` returns the page ending at that message, so a deep
/// link can open on an old message without loading everything newer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ThreadWindow {
    pub limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<MessageId>,
}

/// Every command a client can ask the daemon to perform.
///
/// Tagged `cmd` on the wire. One flat enum is the whole client-facing
/// surface: the CLI, TUI, web bridge, and MCP server all speak these same
/// requests, which is what keeps daemon capabilities client-agnostic (see
/// [`IpcCategory`] for the conceptual grouping). Mutations are expressed as
/// explicit commands with dry-run/preview options rather than free-form
/// state writes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "cmd")]
pub enum Request {
    /// Every forwarded operation authenticates independently; nested wrappers are denied.
    RemoteRead {
        #[serde(default)]
        expected_workspace: Option<ArchiveWorkspaceData>,
        client_id: String,
        mail_secret: mxr_core::RemoteSecret,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        request: Box<Self>,
    },
    GetRemoteReady,
    /// Portable compose preview. Declarations are unpersisted; no upload, audit or token is written.
    PreviewDraft {
        draft: Draft,
        context: DraftSafetyContextData,
        pending_attachments: Vec<mxr_core::DraftAttachment>,
    },
    RemoteAuthority {
        request: crate::RemoteRequest,
    },
    ListEnvelopes {
        label_id: Option<LabelId>,
        account_id: Option<AccountId>,
        limit: u32,
        offset: u32,
        /// A system mailbox (`inbox`, `starred`, `sent`, `drafts`, `spam`,
        /// `trash`, `all_mail`). With no `account_id` it lists that mailbox
        /// across every enabled account; with one, that account's. A daemon
        /// that knows it prefers it to `label_id`; an older one ignores it
        /// and lists `label_id`, so callers keep sending both.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_role: Option<String>,
    },
    ListEnvelopesByIds {
        message_ids: Vec<MessageId>,
    },
    GetEnvelope {
        message_id: MessageId,
    },
    GetBody {
        message_id: MessageId,
    },
    GetInvite {
        message_id: MessageId,
    },
    ListInvites {
        #[serde(default)]
        account_id: Option<AccountId>,
        limit: u32,
    },
    ListCalendarEvents {
        #[serde(default)]
        account_id: Option<AccountId>,
        limit: u32,
        #[serde(default)]
        since_utc: Option<i64>,
    },
    ExportCalendarIcs {
        message_id: MessageId,
    },
    GetCalDavStatus,
    ListCalDavEvents {
        #[serde(default)]
        start_utc: Option<i64>,
        #[serde(default)]
        end_utc: Option<i64>,
        #[serde(default)]
        limit: u32,
    },
    SetCalDavConnection {
        connection: Option<CalDavConnectionData>,
    },
    PushCalendarEventCalDav {
        message_id: MessageId,
        #[serde(default)]
        dry_run: bool,
        #[serde(default)]
        force: bool,
    },
    DeleteCalendarEventCalDav {
        message_id: MessageId,
        #[serde(default)]
        dry_run: bool,
        #[serde(default)]
        force: bool,
    },
    BackfillCalendarInvites {
        #[serde(default)]
        account_id: Option<AccountId>,
    },
    RespondInvite {
        message_id: MessageId,
        action: CalendarInviteActionData,
        dry_run: bool,
    },
    /// Build (without sending) the iCal REPLY for an invite — used by the
    /// "respond with comment" compose path so the SPA / TUI receive the same
    /// `CalendarInviteResponsePreview` the auto-send path uses internally.
    PrepareInviteResponse {
        message_id: MessageId,
        action: CalendarInviteActionData,
    },
    /// Mark a previously-received invite as answered in the local store.
    /// Called by the daemon's send-completion hook after a comment-compose
    /// draft (`Draft.inline_calendar_reply.is_some()`) finishes sending, since
    /// that path bypasses `RespondInvite`.
    MarkInviteAnswered {
        message_id: MessageId,
        attendee_email: String,
        partstat: mxr_core::CalendarPartstat,
    },
    GetHtmlImageAssets {
        message_id: MessageId,
        allow_remote: bool,
    },
    /// Read one bounded chunk of an inline source present in this message's HTML.
    /// Remote web resources and host file sources cannot be requested.
    ReadInlineImage {
        message_id: MessageId,
        source: String,
        offset: u64,
        length: u32,
    },
    DownloadAttachment {
        message_id: MessageId,
        attachment_id: AttachmentId,
        /// Optional user-chosen destination path. When `None`, the daemon
        /// materializes into its internal attachment cache (used by the
        /// open-in-app flow). When `Some`, the daemon writes the bytes
        /// directly to this exact path (parent dirs are created; caller
        /// owns the filename in the path).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
        destination: Option<std::path::PathBuf>,
    },
    /// Describe an attachment for a path-free, integrity-checked transfer.
    /// Validate upload declaration without creating a draft, resource or file.
    PreviewDraftAttachment {
        metadata: DraftAttachment,
    },
    BeginDraftAttachment {
        metadata: DraftAttachment,
    },
    WriteDraftAttachmentChunk {
        draft_id: DraftId,
        account_id: AccountId,
        resource_id: DraftAttachmentId,
        offset: u64,
        data_base64: String,
    },
    FinalizeDraftAttachment {
        draft_id: DraftId,
        account_id: AccountId,
        resource_id: DraftAttachmentId,
    },
    GetAttachmentTransferMetadata {
        message_id: MessageId,
        attachment_id: AttachmentId,
    },
    /// Read one bounded range from a previously described attachment.
    ReadAttachmentChunk {
        message_id: MessageId,
        attachment_id: AttachmentId,
        offset: u64,
        length: u32,
    },
    OpenAttachment {
        message_id: MessageId,
        attachment_id: AttachmentId,
    },
    ListBodies {
        message_ids: Vec<MessageId>,
    },
    GetThread {
        thread_id: ThreadId,
        /// A bounded page of the thread. Omitted returns every message,
        /// which is what the CLI, TUI and MCP keep asking for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<ThreadWindow>,
    },
    /// Paginated list of threads in date-descending order (most-recent
    /// first), with optional account/label filters. Each returned
    /// `Thread` carries its full `message_ids` member list.
    ListThreads {
        account_id: Option<AccountId>,
        label_id: Option<LabelId>,
        limit: u32,
        offset: u32,
        #[serde(default)]
        sort: Option<SortOrder>,
        /// Same meaning as on `ListEnvelopes`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_role: Option<String>,
        /// Return these threads (at most 500), in this order, instead of a
        /// page. Only `account_id` still filters. Unknown ids are left out,
        /// except under an account allowlist, where they are an error.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        thread_ids: Vec<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category_id: Option<CategoryId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_search: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subscription_sender: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        subscriptions: bool,
    },
    ListLabels {
        account_id: Option<AccountId>,
        /// With no `account_id`, return every enabled account's labels
        /// instead of only the default account's. Ignored when
        /// `account_id` is set.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all_accounts: bool,
    },
    /// Unread and total for each system mailbox, summed over the named
    /// account or, with none, every enabled account. A daemon that predates
    /// it answers with an error and callers fall back to summing labels.
    SystemMailboxCounts {
        account_id: Option<AccountId>,
    },
    CreateLabel {
        name: String,
        color: Option<String>,
        account_id: Option<AccountId>,
    },
    DeleteLabel {
        name: String,
        account_id: Option<AccountId>,
    },
    RenameLabel {
        old: String,
        new: String,
        account_id: Option<AccountId>,
    },
    ListCategories {
        account_id: Option<AccountId>,
    },
    ListCategoryMessages {
        category_id: CategoryId,
        account_id: Option<AccountId>,
        limit: u32,
        offset: u32,
    },
    GetCategoryMemberships {
        account_id: Option<AccountId>,
        message_ids: Vec<MessageId>,
        category_ids: Vec<CategoryId>,
    },
    CreateCategory {
        name: String,
    },
    PreviewCategoryName {
        category_id: Option<CategoryId>,
        name: String,
    },
    RenameCategory {
        category_id: CategoryId,
        new_name: String,
    },
    PreviewCategoryMembership {
        account_id: Option<AccountId>,
        message_ids: Vec<MessageId>,
        add_category_ids: Vec<CategoryId>,
        remove_category_ids: Vec<CategoryId>,
    },
    ApplyCategoryMembership {
        preview_token: String,
    },
    PreviewDeleteCategory {
        category_id: CategoryId,
    },
    DeleteCategory {
        preview_token: String,
    },
    UndoCategoryMembership {
        mutation_id: String,
    },

    ListAccounts,
    ListAccountsConfig,
    AuthorizeAccountConfig {
        account: AccountConfigData,
        reauthorize: bool,
    },
    StartAuthSession {
        account: AccountConfigData,
        reauthorize: bool,
        #[serde(default)]
        flow: AuthFlowData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        redirect_port: Option<u16>,
    },
    GetAuthSession {
        session_id: AuthSessionId,
    },
    CancelAuthSession {
        session_id: AuthSessionId,
    },
    CompleteAuthSession {
        session_id: AuthSessionId,
        save_account: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        authorization: Option<AuthCodeData>,
    },
    UpsertAccountConfig {
        account: AccountConfigData,
    },
    /// Writes only `[accounts.<key>] color/tag`. Unlike `UpsertAccountConfig`
    /// it never changes `default_account` or the account's other fields.
    /// `dry_run` computes the same plan and writes nothing.
    SetAccountIdentity {
        key: String,
        color: Option<AccountColor>,
        tag: Option<String>,
        dry_run: bool,
    },
    SetDefaultAccount {
        key: String,
    },
    TestAccountConfig {
        account: AccountConfigData,
    },
    DiscoverAccountSettings {
        email: String,
    },
    ListCompanionApps,
    InstallCompanionApp {
        app: CompanionAppIdData,
    },
    DisableAccountConfig {
        key: String,
    },
    RemoveAccountConfig {
        key: String,
        purge_local_data: bool,
        dry_run: bool,
    },
    RepairAccountConfig {
        account: AccountConfigData,
    },
    /// Preview or apply only the sorting action of a draft rule.
    RuleTreatment {
        form: RuleFormData,
        preview_token: Option<String>,
    },
    RuleCategories {
        form: RuleFormData,
        preview_token: Option<String>,
        #[serde(default)]
        delete: bool,
    },
    ExplainCategoryMembership {
        message_id: MessageId,
        category_id: CategoryId,
    },
    ListRules,
    GetRule {
        rule: String,
    },
    GetRuleForm {
        rule: String,
    },
    UpsertRule {
        rule: serde_json::Value,
    },
    UpsertRuleForm {
        #[serde(default)]
        account_id: Option<AccountId>,
        existing_rule: Option<String>,
        name: String,
        condition: String,
        action: String,
        priority: i32,
        enabled: bool,
    },
    DeleteRule {
        rule: String,
    },
    DryRunRules {
        rule: Option<String>,
        all: bool,
        after: Option<String>,
    },

    ListSavedSearches,
    /// Return unread match counts per saved search. The TUI uses
    /// this to render `(N)` after each tab label. The handler runs
    /// each saved search's query ANDed with `is:unread` and counts
    /// hits; queries that can't be parsed return 0 so the tab strip
    /// stays visible.
    ListSavedSearchUnreadCounts,
    ListSubscriptions {
        account_id: Option<AccountId>,
        limit: u32,
        /// With no `account_id`, list every enabled account's senders instead
        /// of only the default account's. Ignored when `account_id` is set.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all_accounts: bool,
    },
    ListStorageBreakdown {
        account_id: Option<AccountId>,
        group_by: StorageGroupBy,
        limit: u32,
    },
    ListLargestMessages {
        account_id: Option<AccountId>,
        since_days: Option<u32>,
        limit: u32,
    },
    Wrapped {
        account_id: Option<AccountId>,
        since_unix: i64,
        until_unix: i64,
        label: String,
    },
    ListStaleThreads {
        account_id: Option<AccountId>,
        perspective: StaleBallInCourt,
        older_than_days: u32,
        within_days: u32,
        limit: u32,
    },
    ListContactAsymmetry {
        account_id: Option<AccountId>,
        min_inbound: u32,
        limit: u32,
    },
    ListContactDecay {
        account_id: Option<AccountId>,
        threshold_days: u32,
        max_lookback_days: u32,
        limit: u32,
    },
    RefreshContacts,
    RebuildAnalytics,
    /// Walk every message body and recompute `link_count` + `body_word_count`
    /// using the current link-extractor. Drives `mxr doctor --recompute-link-counts`
    /// for users who want the link indicator/search filters to populate on
    /// pre-existing rows without waiting for the next sync.
    RecomputeLinkCounts,
    /// Rewrite the database file to hand free pages back to the disk and turn
    /// on incremental vacuum. `dry_run` only reports what it would reclaim
    /// and whether the disk has room. Writes wait while it runs.
    CompactStore {
        dry_run: bool,
    },
    ListResponseTime {
        account_id: Option<AccountId>,
        direction: ResponseTimeDirection,
        counterparty: Option<String>,
        since_days: Option<u32>,
    },
    ListAccountAddresses {
        account_id: AccountId,
    },
    AddAccountAddress {
        account_id: AccountId,
        email: String,
        primary: bool,
        /// Report what the add would reclassify without writing anything.
        #[serde(default)]
        dry_run: bool,
    },
    RemoveAccountAddress {
        account_id: AccountId,
        email: String,
        /// Report what the remove would reclassify without writing anything.
        #[serde(default)]
        dry_run: bool,
    },
    SetPrimaryAccountAddress {
        account_id: AccountId,
        email: String,
    },
    /// Resolve (and validate ownership of) the effective From address a draft
    /// would send from, without sending. `from == None` resolves to the
    /// account primary; a `Some` override that the account does not own is
    /// rejected. The dry-run/preview path uses this so a preview shows exactly
    /// the From a real send would use, and fails identically on an unowned one.
    ResolveSendFrom {
        account_id: AccountId,
        from: Option<mxr_core::types::Address>,
    },
    GetLlmStatus,
    GetLlmConfig,
    UpdateLlmConfig {
        config: Box<LlmConfigData>,
    },
    /// Re-read `[llm]` from config.toml and apply it to the running daemon,
    /// for edits made outside it (`mxr config set llm.*`, a text editor).
    ReloadLlmConfig,
    /// Store (or replace) a provider key, written by the daemon alone. With
    /// `dry_run` nothing is stored; the reply says what would change.
    SetLlmKey {
        provider: LlmProviderData,
        key: LlmKeySecret,
        #[serde(default)]
        dry_run: bool,
    },
    /// Delete the stored key for a provider. With `dry_run` nothing is
    /// removed; the reply says what would change.
    RemoveLlmKey {
        provider: LlmProviderData,
        #[serde(default)]
        dry_run: bool,
    },
    GetNotificationChimes,
    UpdateNotificationChimes {
        config: Box<NotificationChimesData>,
    },
    /// Change only the given fields of the chime setting, applied to the
    /// current setting under the daemon's config lock, so concurrent clients
    /// (the web, `mxr chimes`) never overwrite each other's other fields.
    PatchNotificationChimes {
        patch: Box<NotificationChimesPatchData>,
    },
    PreviewNotificationChime {
        event: NotificationChimeEventData,
    },
    GetSemanticStatus,
    EnableSemantic {
        enabled: bool,
    },
    InstallSemanticProfile {
        profile: SemanticProfile,
    },
    UseSemanticProfile {
        profile: SemanticProfile,
    },
    ReindexSemantic {
        /// Re-embed every message even when its stored vectors already look
        /// current. Defaults to false: an ordinary reindex skips messages
        /// whose chunks and embeddings match the active profile.
        #[serde(default)]
        force: bool,
    },
    BackfillSemantic,
    CreateSavedSearch {
        name: String,
        query: String,
        #[serde(default)]
        account_id: Option<AccountId>,
        search_mode: SearchMode,
    },
    DeleteSavedSearch {
        name: String,
    },
    /// Patch a saved search by its current name. Any `None` field is left
    /// untouched. `icon` is overloaded to also carry a hex color (the web app
    /// uses it for the pinned-row color tag).
    UpdateSavedSearch {
        name: String,
        new_name: Option<String>,
        query: Option<String>,
        search_mode: Option<SearchMode>,
        sort: Option<mxr_core::types::SortOrder>,
        icon: Option<String>,
        position: Option<i32>,
    },
    RunSavedSearch {
        name: String,
        limit: u32,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        account_id: Option<AccountId>,
    },

    ListEvents {
        limit: u32,
        level: Option<String>,
        category: Option<String>,
        /// Unix-seconds inclusive lower bound on `timestamp`. Optional.
        #[serde(default)]
        since: Option<i64>,
        /// Unix-seconds exclusive upper bound on `timestamp`. Optional.
        #[serde(default)]
        until: Option<i64>,
        /// Free-text `LIKE %term%` over the `summary` column. Optional.
        #[serde(default)]
        search: Option<String>,
        /// Category prefix (e.g. `mutation`, `sync.`). Applied as
        /// `category LIKE <prefix>%`. Optional.
        #[serde(default)]
        category_prefix: Option<String>,
        /// Result offset for paging. Defaults to 0.
        #[serde(default)]
        offset: u32,
    },
    GetLogs {
        limit: u32,
        level: Option<String>,
        /// Free-text substring filter against each log line. Case-insensitive.
        #[serde(default)]
        search: Option<String>,
    },
    /// Distinct categories present in `event_log`, ordered by recency.
    ListEventCategories,
    /// Count events matching the same filter shape as `ListEvents`.
    /// Powers pagination affordances in the diagnostics surfaces.
    CountEvents {
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        category: Option<String>,
        #[serde(default)]
        category_prefix: Option<String>,
        #[serde(default)]
        since: Option<i64>,
        #[serde(default)]
        until: Option<i64>,
        #[serde(default)]
        search: Option<String>,
    },
    GetDoctorReport,
    GenerateBugReport {
        verbose: bool,
        full_logs: bool,
        since: Option<String>,
    },

    Search {
        query: String,
        limit: u32,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        account_id: Option<AccountId>,
        mode: Option<SearchMode>,
        /// `None` asks the daemon for `[search] default_sort`.
        #[serde(default)]
        sort: Option<SortOrder>,
        explain: bool,
        /// Page size comes from `[search] max_results` on the daemon and `limit`
        /// is only the fallback for a daemon that does not know this field.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        limit_from_config: bool,
    },
    SyncNow {
        account_id: Option<AccountId>,
        /// Answer as soon as the sync has started instead of after it
        /// finishes. Defaults to the historical blocking behaviour so an
        /// older client's wire bytes keep meaning what they used to.
        #[serde(default)]
        background: bool,
    },
    /// Preview the accounts an explicit global sync would target. This keeps
    /// the old `SyncNow { account_id: None }` default-account meaning intact.
    PreviewSyncAll,
    /// Start or join a background sync for every enabled sync-capable account.
    SyncAll,
    GetSyncStatus {
        account_id: AccountId,
    },
    /// Is the local copy current: the newest message received in any
    /// mailbox, each account's sync health (last good sync, last error
    /// with its kind and retry time) and the last `limit` arrivals with
    /// the modes they went to. Omit `account_id` for every account: the
    /// freshest mail and the worst sync state. Local reads only. Returns
    /// `ResponseData::Freshness`.
    GetFreshness {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        /// Arrivals to return: default 5, at most 50.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    SetFlags {
        message_id: MessageId,
        #[cfg_attr(feature = "openapi", schema(value_type = u32))]
        flags: MessageFlags,
    },
    SetKeywords {
        message_id: MessageId,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
        #[serde(default)]
        replace: bool,
    },
    Count {
        query: String,
        #[serde(default)]
        account_id: Option<AccountId>,
        mode: Option<SearchMode>,
    },
    SearchAggregation {
        query: String,
        #[serde(default)]
        account_id: Option<AccountId>,
        mode: Option<SearchMode>,
        group_by: SearchAggregationGroupBy,
        #[serde(default)]
        limit: Option<u32>,
    },
    GetHeaders {
        message_id: MessageId,
    },
    ListRuleHistory {
        rule: Option<String>,
        limit: u32,
    },
    Mutation {
        #[serde(flatten)]
        mutation: MutationCommand,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_correlation_id: Option<String>,
    },
    /// Start a mutation as a daemon-side background job. Clients poll
    /// `ListJobs` / `GetJob` for progress and undo ids instead of holding
    /// a long-lived IPC request open.
    StartMutationJob {
        #[serde(flatten)]
        mutation: MutationCommand,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_correlation_id: Option<String>,
    },
    /// List recent daemon-side jobs (mutation batches, future long-running
    /// mail operations) with progress and failure/undo state.
    GetArchiveWorkspace,
    GetRecoveryStatus,
    ActivateRecovery {
        expected_workspace: ArchiveWorkspaceData,
        source_owner_stopped: bool,
        dry_run: bool,
    },
    PrepareRecoveredDraft {
        draft_id: DraftId,
        expected_revision: i64,
        expected_workspace: ArchiveWorkspaceData,
        dry_run: bool,
    },
    PreviewArchive {
        identity: ArchiveIdentityData,
        mutation: MutationCommand,
    },
    SubmitArchive {
        identity: ArchiveIdentityData,
        review_id: String,
        mutation: MutationCommand,
    },
    GetArchiveOperation {
        identity: ArchiveIdentityData,
    },
    /// Resolve `selection` in the daemon and report what `mutation` would
    /// cover: an exact count, thread and account counts, a sample of the
    /// newest messages, and a single-use token. `mutation.message_ids` must be
    /// empty. Changes nothing; no message id list is returned.
    PreviewSelection {
        selection: SelectionData,
        mutation: MutationCommand,
        /// Sample size; the daemon defaults to 20 and caps at 100.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sample_size: Option<u32>,
    },
    /// Run `mutation` over exactly the messages a `PreviewSelection` counted,
    /// as one background job. `job_id` is chosen by the client and makes the
    /// request idempotent: a repeat returns the existing job, so a lost reply
    /// is recovered with `GetJob`. `mutation.message_ids` must be empty and
    /// `selection` and `mutation` must equal the preview's. The job keeps no
    /// undo: it cannot be undone, so the preview is the check.
    StartSelectionJob {
        job_id: String,
        preview_token: String,
        selection: SelectionData,
        mutation: MutationCommand,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_correlation_id: Option<String>,
    },
    ListJobs,
    /// Inspect one daemon-side job by id.
    GetJob {
        job_id: String,
    },
    /// Reverse a recent undoable mutation by id. Available within ~60s of
    /// the mutation landing; daemon refuses with an `Error` response
    /// past that window.
    UndoMutation {
        mutation_id: String,
    },
    /// What `UndoMutation` with this id would reverse, read without changing
    /// anything. `mxr undo --dry-run` asks this, so it refuses the ids the
    /// real undo refuses, with the same messages.
    UndoPreview {
        mutation_id: String,
    },
    Unsubscribe {
        message_id: MessageId,
    },
    UnsubscribePurge {
        address: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        dry_run: bool,
        /// If false, a sender with no usable List-Unsubscribe method previews
        /// the footprint but does not archive it. If true, the daemon still
        /// read-archives the sender footprint and reports that unsubscribe was skipped.
        #[serde(default)]
        archive_on_no_method: bool,
        /// From the dry run. When given, the purge acts on exactly the mail
        /// that preview listed, with the method it showed, once; mail that
        /// arrived since is left alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview_token: Option<String>,
    },
    /// Commit exactly one sender unsubscribe preview. Older daemons reject
    /// this variant instead of silently clearing mail when `archive` is false.
    CommitUnsubscribePreview {
        address: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        preview_token: String,
        archive: bool,
        #[serde(default)]
        archive_on_no_method: bool,
    },
    /// Plans the one unsubscribe request for messages picked by one email
    /// address: the newest message with a usable method. On the same date, a
    /// one-click link beats an http(s) link, which beats mailto. Read-only. The
    /// CLI sends that message through `Unsubscribe`, so the per-message receipt
    /// still applies.
    PlanUnsubscribe {
        message_ids: Vec<MessageId>,
    },
    Snooze {
        message_id: MessageId,
        wake_at: chrono::DateTime<chrono::Utc>,
    },
    Unsnooze {
        message_id: MessageId,
    },
    ListSnoozed,
    /// Toggle the reply-later flag on a message. Local-only metadata —
    /// never roundtrips to the provider. Setting a flag that is already
    /// set refreshes the timestamp, surfacing the message to the top of
    /// the queue.
    SetReplyLater {
        message_id: MessageId,
        flag: bool,
    },
    /// List messages currently flagged for reply-later, ordered by most
    /// recently flagged first.
    ListReplyQueue,
    /// Schedule a reminder for an outbound message: "remind me if no
    /// reply by `remind_at`." Re-sending overwrites any prior reminder
    /// on the same message.
    SetAutoReminder {
        sent_message_id: MessageId,
        remind_at: chrono::DateTime<chrono::Utc>,
    },
    /// Cancel a pending reminder.
    CancelAutoReminder {
        sent_message_id: MessageId,
    },
    /// Schedule an existing draft to be sent at `send_at`. The flusher
    /// loop scans due rows on a 60-second cadence and runs them through
    /// the same `send_stored_draft` pipeline that interactive sends use.
    ScheduleSend {
        #[serde(default)]
        managed_attachments_reviewed: bool,
        #[serde(default)]
        expected_revision: Option<i64>,
        draft_id: DraftId,
        send_at: chrono::DateTime<chrono::Utc>,
        /// A client holds the send for its undo window and will cancel
        /// this before it sends. Kept out of the activity log, which
        /// records the send itself.
        #[serde(default)]
        undo_window: bool,
    },
    /// Cancel a pending scheduled send (the draft itself is preserved).
    CancelScheduledSend {
        draft_id: DraftId,
        #[serde(default)]
        undo_window: bool,
    },
    /// List drafts scheduled to send later that have not fired yet,
    /// soonest first. `account_id: None` lists every account.
    ListScheduledSends {
        #[serde(default)]
        account_id: Option<AccountId>,
    },
    /// List all snippets, alphabetically by name.
    ListSnippets,
    /// Create or update a snippet by name.
    SetSnippet {
        name: String,
        body: String,
        vars: Vec<String>,
    },
    /// Delete a snippet by name. No-op if absent.
    DeleteSnippet {
        name: String,
    },
    /// List tracked deliveries. `filter` is one of "active" (default),
    /// "delivered", "all", "dismissed".
    ListDeliveries {
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default)]
        filter: Option<String>,
    },
    /// Fetch a single delivery, including its source message ids.
    GetDelivery {
        delivery_id: DeliveryId,
    },
    /// Resolve a delivery (mark delivered/done so it leaves the active list).
    ResolveDelivery {
        delivery_id: DeliveryId,
    },
    /// Dismiss a delivery (hide a false positive).
    DismissDelivery {
        delivery_id: DeliveryId,
    },
    /// Take back the last dismiss or manual resolve of a delivery.
    ReopenDelivery {
        delivery_id: DeliveryId,
    },
    /// Re-scan recent mail for deliveries. `dry_run` reports what would be
    /// created/updated without writing. `since_days` bounds the window.
    ScanDeliveries {
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default)]
        since_days: Option<u32>,
        #[serde(default)]
        dry_run: bool,
    },
    /// List outgoing compose signatures, alphabetically by name.
    ListSignatures,
    /// List scoped signature defaults.
    ListSignatureDefaults,
    /// Create or update a signature by name.
    SetSignature {
        name: String,
        body: String,
    },
    /// Delete a signature by name. Also clears defaults pointing at it.
    DeleteSignature {
        name: String,
    },
    /// Set the default signature for a global/account/from-address scope.
    SetSignatureDefault {
        name: String,
        kind: SignatureContextData,
        account_id: Option<AccountId>,
        from_email: Option<String>,
    },
    /// Clear the default signature for a global/account/from-address scope.
    ClearSignatureDefault {
        kind: SignatureContextData,
        account_id: Option<AccountId>,
        from_email: Option<String>,
    },
    /// Resolve the signature to insert into a compose draft.
    ResolveSignature {
        name: Option<String>,
        kind: SignatureContextData,
        account_id: Option<AccountId>,
        from_email: Option<String>,
    },
    /// Per-sender relationship aggregates: volume, response cadence,
    /// open threads. Returns `None` (via `Ok`/`SenderProfileData` with
    /// `present=false`) if the contact is unknown.
    GetSenderProfile {
        account_id: AccountId,
        email: String,
    },
    ListSenders {
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default = "default_sender_limit")]
        limit: u32,
        /// Restrict counts to messages whose `date >= since_unix`.
        /// `None` means "no time bound" (legacy behavior).
        #[serde(default)]
        since_unix: Option<i64>,
    },
    GetRelationshipProfile {
        account_id: AccountId,
        email: String,
    },
    RebuildRelationshipProfile {
        account_id: AccountId,
        email: String,
    },
    /// Rebuild the relationship profile, summary included, of every
    /// contact with mail in the last `since_days` days, backfilled mail
    /// included. Background work summarises only contacts whose mail arrived
    /// live; this is how older contacts get one. `dry_run` counts the
    /// contacts and model calls without writing or calling the model.
    RebuildRelationshipProfiles {
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default = "default_relationship_rebuild_since_days")]
        since_days: u32,
        #[serde(default)]
        dry_run: bool,
    },
    ListCommitments {
        account_id: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        email: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<CommitmentStatusData>,
    },
    ResolveCommitment {
        commitment_id: String,
    },
    ReopenCommitment {
        commitment_id: String,
    },
    GetUserVoice {
        account_id: AccountId,
    },
    RebuildUserVoice {
        account_id: AccountId,
    },
    HumanizerScore {
        text: String,
    },
    HumanizerRewrite {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_iterations: Option<u8>,
    },
    /// List senders who've sent inbound messages but don't have a
    /// screener decision yet.
    ListScreenerQueue {
        account_id: AccountId,
        #[serde(default = "default_screener_limit")]
        limit: u32,
        /// Every sender ever without a decision, in any folder. The default
        /// is the set the desk's Screener count counts: inbox mail from
        /// senders first seen in the last 14 days, so the count and the
        /// list always agree (and `limit` only applies with `all_senders`).
        #[serde(default)]
        all_senders: bool,
    },
    /// All screener decisions for an account.
    ListScreenerDecisions {
        account_id: AccountId,
    },
    /// Set or update the screener disposition for one sender.
    SetScreenerDecision {
        account_id: AccountId,
        sender_email: String,
        disposition: ScreenerDispositionData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route_label: Option<String>,
    },
    /// Clear an existing screener decision (returns the sender to
    /// "no decision yet" state).
    ClearScreenerDecision {
        account_id: AccountId,
        sender_email: String,
    },
    /// Summarize a thread using the configured LLM (structured prompt in
    /// `handler/summarize.rs`; no fixed sentence-count contract). Returns
    /// `LlmDisabled` when LLM is not configured.
    SummarizeThread {
        thread_id: ThreadId,
    },
    /// Return per-message triage verdicts for a search query. Cached
    /// messages are returned without an LLM call; uncached messages use
    /// the same summarizer verdict format as `SummarizeThread`.
    TriageSearch {
        query: String,
        #[serde(default = "default_search_limit")]
        limit: u32,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default)]
        mode: Option<SearchMode>,
        #[serde(default)]
        sort: Option<SortOrder>,
    },
    /// Generate an LLM draft — a new message, a reply from compose, or a
    /// reply from the reader — grounded on the conversation (when any) plus
    /// the recipient relationship/voice profile. The tone and length are
    /// inferred from how the user writes to this person unless `register` /
    /// `length_hint` override them. The result is never auto-sent.
    ///
    /// Modes (resolved by the daemon):
    /// - `thread_id` set → reply to that thread.
    /// - `source_message_id` set → reply to the thread containing it.
    /// - neither → a brand-new message (requires `to`).
    ///
    /// `account_id` is required for a new message and derived from the thread
    /// otherwise.
    DraftCompose {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Address>,
        /// The user's purpose/instruction (e.g. "follow up on pricing",
        /// "decline politely").
        instruction: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_message_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        register: Option<VoiceRegisterData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length_hint: Option<DraftLengthHintData>,
    },
    DraftRefine {
        draft_id: DraftId,
        knobs: DraftRefineKnobsData,
        /// The text to refine, when the editor has changes the stored draft
        /// doesn't yet; the stored body otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    /// Writing help for the text in a draft's body region: write it, finish
    /// what is typed, polish it or edit a selection. Returns a proposal; the
    /// draft is not changed until `ApplyComposeProposal`. A separate command
    /// from `DraftCompose`, so a daemon that predates it rejects it as unknown
    /// instead of drafting over the typed text.
    ComposeAssist {
        draft: DraftTargetData,
        /// The user's text region only: no signature, no forward header.
        text: String,
        #[serde(default)]
        selection: Option<TextRangeData>,
        #[serde(default)]
        action: Option<AssistActionData>,
        #[serde(default)]
        instruction: Option<String>,
        #[serde(default)]
        adjust: AssistAdjustData,
        /// A catalogue model for this draft only. Does not change the
        /// persistent compose default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The id of a proposal to revise. The model is shown that proposal's
        /// text and the instruction is applied to it; `text` stays the user's
        /// own text, which the check and the diff still run against. Absent on
        /// a first request.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revise: Option<String>,
    },
    /// Accept a proposal: write its text into the stored draft's text region,
    /// keeping the signature and forward header, if that region still hashes
    /// to the proposal's `base`.
    ApplyComposeProposal {
        proposal_id: String,
        draft_id: DraftId,
    },
    /// Replay the user's most recent replies: draft each one from what was
    /// known just before they replied, and compare with what they sent.
    /// Calls the configured LLM once per case; nothing is saved or sent.
    #[serde(rename = "DraftEvalWithPolicy", alias = "DraftEval")]
    DraftEval {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        limit: u32,
        /// Also run the configured humanizer rewrite model for each replay.
        /// Kept off by default so `--set mine` measures the drafting model.
        #[serde(default, skip_serializing_if = "is_false")]
        rewrite: bool,
    },
    /// Draft the labelled compose corpus with the configured LLM and grade
    /// each draft against what its case required. Nothing is saved or sent.
    /// A separate request, not a field on `DraftEval`: a daemon that predates
    /// it rejects the unknown command, instead of ignoring a field and
    /// replaying the user's own mail.
    DraftEvalQuick,
    /// Read stored fallback decisions only. The limit is capped at 10,000.
    ClassifyReport {
        account_id: Option<AccountId>,
        limit: u32,
    },
    /// Compare only versions actually retained in this mailbox.
    ClassifyCompare {
        account_id: Option<AccountId>,
        policy_version: String,
        limit: u32,
    },
    /// Measure today's classifier against labelled scenarios in stored mail:
    /// sender, home, asks and records. Local; nothing is changed or sent.
    ClassifyEval {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        set: ClassifyEvalSetData,
    },
    PrepareReply {
        message_id: MessageId,
        reply_all: bool,
    },
    /// Create or return the canonical unsent reply draft for this conversation.
    EnsureReplyDraft {
        message_id: MessageId,
        reply_all: bool,
        #[serde(default)]
        dry_run: bool,
    },
    /// Change the audience of an existing reply without replacing its content.
    SetReplyDraftAudience {
        draft_id: DraftId,
        reply_all: bool,
        expected_revision: i64,
        #[serde(default)]
        dry_run: bool,
    },
    PrepareForward {
        message_id: MessageId,
    },
    SendDraft {
        #[serde(default)]
        send_identity: Option<mxr_core::SendIdentity>,
        draft: Draft,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        override_safety_token: Option<String>,
        /// Send only while `ScheduleSend` still holds this draft. If the
        /// hold is gone, someone cancelled it, and nothing is sent.
        #[serde(default)]
        only_if_held: bool,
    },
    GetSendOutcome {
        account_id: AccountId,
        operation_id: String,
    },
    /// Resume a historical false-unknown only from matched local gate evidence.
    RecoverSendOutcome {
        account_id: AccountId,
        operation_id: String,
        dry_run: bool,
        #[serde(default)]
        expected_evidence_sha256: Option<String>,
    },
    SaveDraft {
        draft: Draft,
    },
    SendStoredDraft {
        #[serde(default)]
        managed_attachments_reviewed: bool,
        #[serde(default)]
        send_identity: Option<mxr_core::SendIdentity>,
        draft_id: DraftId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        override_safety_token: Option<String>,
    },
    /// Run the safety pipeline against a draft without actually sending.
    /// Mirrors the gate that `SendDraft` and `SendStoredDraft` apply
    /// before reaching the provider, so callers can preview the report
    /// from `mxr send --check`, `mxr compose --check`, or the TUI
    /// confirm modal.
    CheckDraftSafety {
        draft: Draft,
        #[serde(default)]
        context: DraftSafetyContextData,
    },
    /// Extract per-draft commitment candidates (deterministic prefilter
    /// plus LLM, gated by `LlmFeature::Commitments`). Persists into
    /// `draft_commitment_candidates`; on successful send, candidates
    /// promote to `contact_commitments`.
    ExtractDraftCommitments {
        draft: Draft,
    },
    /// Explain an entity (email or free-text term) using local
    /// evidence. Returns a person summary for emails, a citation-
    /// backed summary for terms, and a candidate list for ambiguous
    /// queries.
    ExplainEntity {
        account_id: AccountId,
        query: String,
        #[serde(default = "default_whois_limit")]
        limit: u32,
    },
    /// Find people in the local archive who have answered similar
    /// questions before. Ranking distinguishes answerers from askers.
    FindExpert {
        account_id: AccountId,
        query: String,
        #[serde(default)]
        include_self: bool,
        #[serde(default = "default_expert_limit")]
        limit: u32,
    },
    /// Suggest "maybe include" recipients given a draft. Excludes
    /// addresses already on the draft and never reveals Bcc'd
    /// addresses from prior threads.
    SuggestCollaborators {
        draft: Draft,
        #[serde(default = "default_suggest_recipients_limit")]
        limit: u32,
    },
    /// Render a thread briefing for someone returning to a dormant
    /// thread. Cached unless `refresh = true`.
    GetThreadBriefing {
        thread_id: ThreadId,
        #[serde(default)]
        refresh: bool,
    },
    /// Render a recipient briefing for compose-time context.
    GetRecipientBriefing {
        account_id: AccountId,
        email: String,
        #[serde(default)]
        refresh: bool,
    },
    /// Add a contact to the cadence watchlist.
    WatchCadence {
        account_id: AccountId,
        email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_days: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default)]
        allow_list_sender: bool,
    },
    /// Remove a contact from the cadence watchlist.
    UnwatchCadence {
        account_id: AccountId,
        email: String,
    },
    /// List currently watched contacts.
    ListCadenceWatch {
        account_id: AccountId,
    },
    /// List watched contacts whose interval since last contact has
    /// exceeded their cadence (override or contact p50, default 30d).
    ListCadenceDrift {
        account_id: AccountId,
    },
    /// Recommend the bucket (weekday, hour) at which the recipient
    /// is fastest to reply. When `proposed_at` is set, the response
    /// also includes the proposed slot's expected reply time so the
    /// caller can render a delta against the recipient's best bucket.
    SendTimeRecommendation {
        account_id: AccountId,
        recipients: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proposed_at: Option<chrono::DateTime<chrono::Utc>>,
    },
    /// Walk every thread in the account whose latest message is
    /// within `since_days` days, run the LLM-backed decision-log
    /// extractor on each candidate, and persist new entries.
    /// Idempotent: re-running with the same thread content does
    /// not produce duplicate rows (source_hash dedupes).
    RebuildDecisionLog {
        account_id: AccountId,
        #[serde(default = "default_decision_log_since_days")]
        since_days: u32,
    },
    /// Fetch a single decision-log row by id. Returns
    /// `ResponseData::DecisionDetail` with `Option<DecisionLogEntryData>`
    /// — `None` means the id is unknown (not an error).
    GetDecision {
        id: String,
    },
    /// List entries from the decision log. Optional topic and
    /// since-days filters.
    ListDecisionLog {
        account_id: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since_days: Option<u32>,
        #[serde(default = "default_decision_log_limit")]
        limit: u32,
    },
    /// Citation-validated archive question. Returns a Markdown answer
    /// plus the cited source messages; LLM-fabricated citations
    /// (msg ids not in the retrieved set) are rejected at the daemon.
    ArchiveAsk {
        question: String,
        #[serde(default)]
        filters: ArchiveAskFiltersData,
        #[serde(default = "default_archive_ask_limit")]
        limit: u32,
    },
    /// List the replies you owe for an account. By default this is the
    /// desk's You owe lane: mail from people, in the inbox, from someone
    /// you are in conversation with, ranked by how far past your usual
    /// pace with them it is. `all` returns the raw list instead: every
    /// thread whose latest inbound has not been followed by an outbound,
    /// ranked by overdue ratio.
    ListOwedReplies {
        account_id: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        older_than_days: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within_days: Option<u32>,
        #[serde(default = "default_owed_reply_limit")]
        limit: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    DeleteDraft {
        draft_id: DraftId,
        #[serde(default)]
        expected_revision: Option<i64>,
    },
    /// Fetch a single locally-stored draft by id (for editing in place).
    /// Returns `ResponseData::Draft`; errors when no such draft exists.
    GetDraft {
        draft_id: DraftId,
    },
    /// Update a locally-stored draft in place, keyed by `draft.id`. Preserves
    /// the draft's `created_at`; only drafts still in `'draft'` status are
    /// editable. Errors when the draft is missing or already sending/sent.
    UpdateDraft {
        draft: Draft,
    },
    /// Save draft to the mail server (e.g. Gmail Drafts folder).
    SaveDraftToServer {
        draft: Draft,
    },
    ListDrafts,
    ListDraftSyncStatuses {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    GetDraftSyncStatus {
        draft_id: DraftId,
    },
    RetryDraftSync {
        draft_id: DraftId,
    },
    ResolveDraftConflict {
        draft_id: DraftId,
        resolution: DraftConflictResolution,
        #[serde(default)]
        expected_revision: Option<i64>,
    },
    /// List drafts that look orphaned mid-send: status `'sending'` with
    /// a stale `last_heartbeat_at` (or `status_updated_at` fallback)
    /// older than 1h. Query their send outcome before taking any action;
    /// startup preserves uncertain submissions.
    ListOrphanedDrafts,
    /// Check an orphaned draft conservatively: uncertain or sent rows
    /// refuse reset. Already-`'draft'` rows return the no-op variant.
    /// Query the retained send outcome rather than resending blindly.
    ResetOrphanedDraft {
        draft_id: DraftId,
    },
    ExportThread {
        thread_id: ThreadId,
        format: ExportFormat,
    },
    ExportSearch {
        query: String,
        #[serde(default)]
        account_id: Option<AccountId>,
        format: ExportFormat,
    },

    /// Declare a cooperative client identity before any requests or events.
    /// Token transports authenticate first. The kind is fixed for the entire
    /// connection; an exact protocol match is required. Success is `Ack`.
    DeclareClient {
        kind: ClientKind,
        protocol_version: u32,
    },
    /// Limit this connection to strict local reads for the rest of its life,
    /// after `DeclareClient`. The daemon then refuses any request that could
    /// change mail, contact a provider or the network, call a model, or send
    /// or export anything. There is no request that lifts the limit. Success
    /// is `Ack`.
    RestrictToLocalReads,
    GetStatus,
    /// Build identity only: protocol, version, build id and pid. Answers
    /// without touching the store, so version checks stay cheap under load.
    /// Older daemons reject it; callers fall back to [`Request::GetStatus`].
    GetDaemonIdentity,
    GetEventChanges {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    Ping,
    Shutdown,
    /// In-band authentication handshake for token-bearing transports
    /// (phase 5, transport adapters). Raw framed IPC carries no headers, so a
    /// transport with no implicit peer identity (`PeerAuth::TokenRequired`,
    /// e.g. the TCP-loopback adapter) authenticates by sending this as the
    /// FIRST request on the connection. The serve core gates every other
    /// request on that connection behind a successful `Authenticate`, replying
    /// `IpcErrorKind::Auth` until then. On transports that DO carry implicit
    /// trust (UDS peer creds, in-process, stdio) the handshake is a harmless
    /// no-op that returns [`ResponseData::Authenticated`]. Additive only — no
    /// `IPC_PROTOCOL_VERSION` bump: old clients never emit it, and the only
    /// transport that requires it (TCP) is itself new.
    Authenticate {
        /// Bearer token, matched against the daemon's token store (env
        /// `MXR_DAEMON_TOKEN` or the daemon token file).
        token: String,
    },

    /// Paginated reverse-chron list of activity rows.
    ListActivity {
        filter: ActivityFilter,
        limit: u32,
        cursor: Option<ActivityCursor>,
    },
    /// Total matching rows (UI badge counts).
    CountActivity {
        filter: ActivityFilter,
    },
    /// Grouped counts over a time window.
    ActivityStats {
        since: i64,
        until: i64,
        group_by: ActivityStatGroupBy,
    },
    /// Export matching rows in CSV / JSON / NDJSON. When `path` is set the
    /// daemon writes the file; otherwise it returns the body inline (capped).
    ExportActivity {
        filter: ActivityFilter,
        format: ActivityExportFormat,
        path: Option<String>,
    },
    /// Tombstone rows (set `redacted=1`, clear `context_json`). Either
    /// `ids` is non-empty OR `filter` is `Some` — not both, not neither.
    RedactActivity {
        ids: Vec<i64>,
        filter: Option<ActivityFilter>,
        dry_run: bool,
    },
    /// Hard-delete rows older than `before_ts`. Retention pruner uses this.
    PruneActivity {
        before_ts: i64,
        tier: Option<ActivityTier>,
        dry_run: bool,
    },
    /// Stop recording new rows. `until_ts=None` is indefinite.
    PauseActivity {
        until_ts: Option<i64>,
    },
    /// Resume recording.
    ResumeActivity,

    /// List all saved filter presets, most-recently-used first.
    ListSavedActivityFilters,
    /// Fetch a single preset by slug.
    GetSavedActivityFilter {
        slug: String,
    },
    /// Create or update a preset (slug is the primary key).
    UpsertSavedActivityFilter {
        slug: String,
        name: String,
        filter: ActivityFilter,
    },
    /// Delete a preset by slug.
    DeleteSavedActivityFilter {
        slug: String,
    },

    /// Resolve a time phrase ("fri 3", "tomorrow 9am", "in 2d") in the
    /// daemon's local zone with the user's snooze hours. Read-only; clients
    /// preview with it and send the chosen instant to the real mutation.
    ResolveTime {
        input: String,
        /// Anchor for relative phrases. Defaults to the daemon's clock;
        /// set it for reproducible output.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        now: Option<chrono::DateTime<chrono::Utc>>,
        /// IANA zone to resolve in, such as "Europe/London". The web app
        /// sends the browser's zone because the browser may not be on the
        /// daemon's machine; omitted means the daemon's local zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
    },

    /// What the store knows about a conversation (relationship with the
    /// main counterparty, whether you owe a reply, open promises). No
    /// model; read-only. Returns `ResponseData::ThreadContext`.
    GetThreadContext {
        thread_id: ThreadId,
    },
    /// One-sentence gist and the ask, from the configured model, cached per
    /// thread and latest message. Read-only. Returns
    /// `ResponseData::ThreadGist`; an unavailable model is a status, not an
    /// error.
    GetThreadGist {
        thread_id: ThreadId,
        #[serde(default)]
        refresh: bool,
    },
    /// The desk: what needs you rather than what arrived. Replies you owe,
    /// promises coming due, threads waiting on someone, and new mail from
    /// people, each row with a reason; plus counts for everything else.
    /// Pure local store reads, no LLM. `account_id: None` covers every
    /// enabled account.
    GetDesk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        /// Rows returned per lane; each lane still reports its full total.
        #[serde(default = "default_desk_lane_limit")]
        lane_limit: u32,
    },
    /// "Done waiting": take threads you wrote last off the desk's Waiting
    /// lane until a new message arrives in them. `dry_run` returns the same
    /// selection without writing.
    DismissDeskThreads {
        thread_ids: Vec<ThreadId>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Undo `DismissDeskThreads`: the threads wait again.
    RestoreDeskThreads {
        thread_ids: Vec<ThreadId>,
    },

    /// Find promises the sender makes in a draft or a sent message, with
    /// each due phrase resolved in `time_zone`. Read-only and capped by a
    /// short budget, so a send never waits on it. Returns
    /// `ResponseData::Promises`; an unavailable or slow model is a status.
    DetectPromises {
        source: PromiseSourceData,
        /// Anchor for relative due phrases; defaults to the daemon's clock.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        now: Option<chrono::DateTime<chrono::Utc>>,
        /// IANA zone to resolve due phrases in; defaults to the daemon's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
    },
    /// Keep a promise from a message you sent as an open commitment due at
    /// `due_at`, so it comes back when due. Idempotent per message and
    /// promise: recording it again moves the date. `dry_run` returns what
    /// would be stored without writing. Returns `ResponseData::RecordedPromise`.
    RecordPromise {
        message_id: MessageId,
        what: String,
        due_at: chrono::DateTime<chrono::Utc>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Whether the optional `ms-todo` executable is installed on the daemon.
    GetMicrosoftTodoStatus,
    /// Link one to-do with Microsoft To Do. Preview never executes the CLI;
    /// committing requires the fingerprint returned by that preview.
    SendTodoToMicrosoft {
        todo_id: String,
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default)]
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fingerprint: Option<String>,
    },
    /// Reconcile explicitly linked tasks within the selected account. With
    /// no account, external profiles select only their allowed enabled accounts.
    /// A preview reads ms-todo's cache but changes neither application's tasks.
    SyncMicrosoftTodos {
        todo_id: Option<String>,
        #[serde(default)]
        account_id: Option<AccountId>,
        #[serde(default)]
        dry_run: bool,
    },
    /// The Todos runway: Now, Coming up by week, Later, Whenever and Done
    /// this week, with the headline, the empty state and the catch-up
    /// count. `mark_seen` records that Todos was opened, so the next
    /// "expired since you last looked" counts from now. Returns
    /// `ResponseData::TodoRunway`.
    GetTodoRunway {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        mark_seen: bool,
    },
    /// Rows in one state, newest change first: `expired` is the Expired
    /// list. Returns `ResponseData::Todos`.
    ListTodos {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        state: TodoStateData,
        #[serde(default = "default_todo_limit")]
        limit: u32,
    },
    /// One row with every field's provenance. Takes a full id or a unique
    /// prefix. Returns `ResponseData::Todo`.
    GetTodo {
        todo_id: String,
    },
    GetTodoPaymentDetails {
        todo_id: String,
    },
    /// Tick off, reopen or mark "not a to-do". Returns
    /// `ResponseData::TodoChange`.
    SetTodoState {
        todo_ids: Vec<String>,
        action: TodoStateActionData,
        #[serde(default)]
        dry_run: bool,
    },
    /// Four distinct user corrections. Wrong details requires edits and does
    /// not change the row until saved. Quotes are immutable source evidence.
    CorrectTodo {
        todo_id: String,
        reason: TodoCorrectionData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        #[serde(default)]
        edits: Vec<TodoEditData>,
        #[serde(default)]
        dry_run: bool,
    },
    UndoTodoCorrection {
        todo_id: String,
        correction_id: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Preview or accept one evidence-backed later-mail resolution.
    ResolveTodoSuggestion {
        todo_id: String,
        suggestion_id: String,
        action: TodoResolutionActionData,
        #[serde(default)]
        dry_run: bool,
    },
    /// Show the row on your own date ("mon 9am", "in 3d", RFC3339), or
    /// clear it with `when: None`. Resolved in `time_zone`, else the
    /// daemon's. Returns `ResponseData::TodoChange`.
    ScheduleTodo {
        todo_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Correct fields; the row is yours from then on. Returns
    /// `ResponseData::TodoChange`.
    UpdateTodo {
        todo_id: String,
        edits: Vec<TodoEditData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Make a to-do from a message yourself. `kind` defaults to `other`;
    /// `due` is a phrase or RFC3339. Returns `ResponseData::TodoChange`.
    CreateTodo {
        message_id: MessageId,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// The first run's one-time catch-up batch. Returns
    /// `ResponseData::TodoCatchup`.
    GetTodoCatchup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// Keep or let go in the catch-up; `let_go_all` takes every row still
    /// waiting. Returns `ResponseData::TodoChange`.
    SetTodoCatchup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        decision: TodoCatchupDecisionData,
        #[serde(default)]
        dry_run: bool,
    },
    /// Every keyboard shortcut in every client, from the one definition
    /// with the person's `keys.toml` applied (blueprint chapter 35).
    /// Returns `ResponseData::Keymap`.
    GetKeymap,
    /// Change `keys.toml`: an action's keys, or the single-key switch.
    /// Nothing is written on a dry run or when the change has problems
    /// (a key another action has). Returns `ResponseData::KeysUpdate`.
    UpdateKeys {
        change: KeysChangeData,
        #[serde(default)]
        dry_run: bool,
    },
    /// How a mode explains itself: header, empty states, why template,
    /// keys, the `?` explanation and its hints with whether each was
    /// dismissed. `mode: None` returns every shipped mode. Returns
    /// `ResponseData::ModeGuides`.
    GetModeGuide {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    /// Dismiss a hint on this profile, so it never shows again in any
    /// client; `seen: false` brings it back. Returns
    /// `ResponseData::ModeGuides` with every mode the hint attaches in, or
    /// `ResponseData::HintSeen` for a "Next time" hint
    /// (`next-time.<action id>`, D171).
    SetHintSeen {
        hint: String,
        #[serde(default = "default_true")]
        seen: bool,
    },
    /// Mark only the exact Todos or Notices row revision that was opened or
    /// peeked. Does not read the source email or complete/let go of the row.
    /// Returns `Ack`; dry runs validate without writing.
    SetModeRowSeen {
        account_id: AccountId,
        mode: ModeKindData,
        row_id: String,
        revision: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Now, the front page: People, Due soon, one Notices card and an
    /// evening newsletter pick, at most three items each, with "and N more"
    /// lines and the clear state. Local reads only. Returns
    /// `ResponseData::Now`.
    GetNow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// The rail: Now, the five modes and Inbox in order, each with its
    /// key, count, badge (work only: Now) and whether it is built or an
    /// early version on an existing view, plus the pages under More.
    /// Returns `ResponseData::Rail`.
    GetRail {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// Which modes hold a thread and why, computed from the desk's lanes,
    /// open to-dos, the sender classifier and per-mode done marks. Name
    /// the thread by `thread_id`, by one of its messages, or many at once
    /// in `thread_ids` (at most 100). Returns `ResponseData::ModeMembership`.
    GetModeMembership {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        thread_ids: Vec<ThreadId>,
        /// Keep only the newest `limit` messages' asks, assessments and
        /// pending asks in each answer. Omitted returns every message's
        /// evidence, which the CLI and TUI still read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// One preview per thread in `thread_ids` (at most 100): subject, the
    /// latest sender, date and snippet, counts and an attachment flag, with
    /// no bodies. Unknown ids are left out. Returns
    /// `ResponseData::ThreadPreviews`.
    GetThreadPreviews {
        thread_ids: Vec<ThreadId>,
    },
    /// Now's arrivals line (D119): every inbound email first seen since Now
    /// was last opened (at most 24 hours back), counted once by where it
    /// went, plus "Not sure" questions and the weekly track record.
    /// `mark_seen` starts a visit: the window then runs from the visit
    /// before. `since` is the window start of the visit a client already
    /// has open (the `since` it was answered): a read that doesn't mark
    /// then keeps that window instead of working one out again, so a Now
    /// that stays open polls the same window all visit. Returns
    /// `ResponseData::Arrivals`.
    GetArrivals {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        mark_seen: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<chrono::DateTime<chrono::Utc>>,
    },
    /// The emails behind one count of the arrivals line, newest first:
    /// exactly as many as the count. `since`/`until` default to the line's
    /// window; `bucket` omitted lists every arrival. Returns
    /// `ResponseData::ArrivalList`.
    ListArrivals {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bucket: Option<ArrivalBucketData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<chrono::DateTime<chrono::Utc>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<chrono::DateTime<chrono::Utc>>,
        #[serde(default = "default_arrivals_limit")]
        limit: u32,
    },
    /// Where each email went when it arrived and where it is now, for
    /// Inbox's mode chips. At most 200; emails older than the ledger are
    /// left out. Returns `ResponseData::ArrivalModes`.
    GetArrivalModes {
        message_ids: Vec<MessageId>,
    },
    /// Move one email to a mode (`X`), or with `sender` set the sender's
    /// mode for all their mail (`K`). Messages, Notices and Newsletters move
    /// it; Todos and Records add it there (a to-do, a record). Takes effect
    /// in every client at once and is stored as a correction. `source:
    /// "not_sure"` answers a Not-sure question. Returns
    /// `ResponseData::MessageMoved` with the id `UndoMove` takes.
    MoveMessage {
        message_id: MessageId,
        mode: ModeKindData,
        #[serde(default)]
        sender: bool,
        #[serde(default)]
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Put a move back exactly as it was. Undoing twice changes nothing.
    /// Returns `ResponseData::MoveUndone`.
    UndoMove {
        correction_id: i64,
    },
    /// Every move, sender mode and Not-sure answer, newest first. Returns
    /// `ResponseData::Corrections`.
    ListCorrections {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default = "default_corrections_limit")]
        limit: u32,
    },
    /// Done here: the thread leaves `mode` until a new message arrives
    /// (Todos ticks its open rows off). When no other mode holds the
    /// thread and `modes.archive_on_last_done` is on, it is archived at
    /// the provider too. Each outcome carries the handoff copy. `dry_run`
    /// returns the same plan without changing anything; the real run
    /// returns one `mutation_id` for `UndoMutation`. Records has no done.
    /// In Todos, `todo_ids` ticks off only those rows; Todos lets go of a
    /// thread only once none of its to-dos is open. `sender` adds every
    /// thread of that sender's in the mode (Notices or Newsletters), resolved
    /// here so the preview and the run cover the same set. Returns
    /// `ResponseData::ModeDone`.
    SetModeDone {
        #[serde(default)]
        thread_ids: Vec<ThreadId>,
        mode: ModeKindData,
        #[serde(default)]
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        todo_ids: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender: Option<ModeDoneSenderData>,
    },
    DismissImportance {
        #[serde(default)]
        message_ids: Vec<MessageId>,
        #[serde(default)]
        thread_ids: Vec<ThreadId>,
    },
    /// Messages: people you talk with, one row each, in four bands (Your
    /// turn, Pinned, Recent, Quiet), each row with its topics, a preview
    /// of what they asked and your usual pace. Your turn shares the one
    /// owed rule with Now. `filter` keeps only rows matching its turn,
    /// unread and past-pace settings; `limit` caps Recent and Quiet
    /// (totals count everything). The top-level `turn` is the older
    /// spelling of `filter.turn`; when both are given, the filter's wins.
    /// Local reads only. Returns `ResponseData::Messages`.
    ListMessages {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<MessagesTurnData>,
        #[serde(default)]
        filter: MessagesFilterData,
        #[serde(default = "default_messages_limit")]
        limit: u32,
    },
    /// One person's page (or a group's): the relationship line, every
    /// topic, and the selected topic as a conversation of new texts.
    /// `person` is a row id (`person:<email>`, `group:<thread_id>`) or an
    /// address. `topic` picks the conversation; by default the one whose
    /// turn it is, else the latest. Returns `ResponseData::PersonPage`.
    GetPerson {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        person: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<ThreadId>,
        /// False returns only the profile (row, relationship line, topics):
        /// no conversation and no message text, as a hover card needs.
        #[serde(default = "default_true", skip_serializing_if = "is_true")]
        conversation: bool,
    },
    /// Got it: a short acknowledgement on `thread_id`, in your usual
    /// greeting and sign-off for that person, built from a template with
    /// no model. A preview (the default) returns the exact plan and a
    /// `preview_token`. A send (`dry_run: false`) needs that token, issued
    /// within the last minute, and the previewed text: it goes only when
    /// the recipient, sender, target message and text all still match,
    /// and never twice for the same message. Returns
    /// `ResponseData::MessagesAck`.
    AckMessage {
        thread_id: ThreadId,
        #[serde(default = "default_true")]
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect_text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview_token: Option<String>,
    },
    /// Merge addresses into one person, by hand (D117): `into` becomes the
    /// person's primary address. `dry_run` shows the result without
    /// storing it. Returns `ResponseData::PersonMerge`.
    MergePeople {
        account_id: AccountId,
        into: String,
        addresses: Vec<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Take an address back out of its person. Returns
    /// `ResponseData::PersonMerge`.
    SplitPerson {
        account_id: AccountId,
        address: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Merges mxr suggests: the same name on addresses you've written to.
    /// It never merges on its own. Returns `ResponseData::MergeSuggestions`.
    ListMergeSuggestions {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// Records' ledger: records newest first by transaction date, one page
    /// of `limit` from `offset`, with month counts and totals, facet counts
    /// and the "coming up" strip over every matching record. Local reads
    /// only. Returns `ResponseData::RecordLedger`.
    ListRecords {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        filter: RecordFilterData,
        #[serde(default = "default_record_limit")]
        limit: u32,
        #[serde(default)]
        offset: u32,
    },
    /// Subscriptions: receipts and invoices from one issuer for one
    /// product at a steady cadence, with their history, price changes,
    /// next charge, status and totals per currency. Worked out from the
    /// records on each call; local reads only. Returns
    /// `ResponseData::RecordSubscriptions`.
    ListRecordSubscriptions {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// One record's card: every field with its provenance, its documents
    /// and its source emails. Takes a full id or a unique prefix. Returns
    /// `ResponseData::Record`.
    GetRecord {
        record_id: String,
    },
    /// The answer box. A query that matches record fields returns the field
    /// asked for, with no model; only when no record matches does it fall
    /// back to `ArchiveAsk` (when `fallback`), and says so. Returns
    /// `ResponseData::RecordAnswer`.
    AnswerFromRecords {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default = "default_true")]
        fallback: bool,
        /// Records in "also matching" after the answer.
        #[serde(default = "default_answer_limit")]
        limit: u32,
        /// Every match as a list, whatever the query asks for: "Show all".
        #[serde(default)]
        list: bool,
        /// The page of a list: where it starts and how many records.
        #[serde(default)]
        offset: u32,
        #[serde(default = "default_answer_list_limit")]
        list_limit: u32,
    },
    /// Correct a record's field, confirm it, or confirm the whole card. A
    /// correction is yours from then on and wins over every re-run.
    /// `apply_to_sender` with an issuer name renames this sender's issuer
    /// on every record, now and later. Returns `ResponseData::RecordChange`.
    SetRecordField {
        record_id: String,
        edit: RecordEditData,
        #[serde(default)]
        apply_to_sender: bool,
        #[serde(default)]
        dry_run: bool,
    },
    /// "Not a record" (or back again with `restore`). The email is never
    /// touched, and a dismissed record is never filed again. Returns
    /// `ResponseData::RecordChange`.
    DismissRecord {
        record_ids: Vec<String>,
        #[serde(default)]
        restore: bool,
        #[serde(default)]
        dry_run: bool,
    },
    /// File an email as a record by hand, as `kind` when given. The dry run
    /// returns the card that would be filed, from the same plan the real
    /// filing writes. Returns `ResponseData::RecordChange`.
    FileRecord {
        message_id: MessageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<RecordKindData>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Always or never file mail from this message's sender (`verdict:
    /// None` clears it). "Always" also files the sender's mail already
    /// here. Returns `ResponseData::RecordChange`.
    SetRecordSender {
        message_id: MessageId,
        /// always | never
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verdict: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<RecordKindData>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Export the matching records as CSV, and their PDFs to
    /// `attachments_dir` when given. The dry run reports the row count,
    /// totals, unchecked rows and missing PDFs for the same rows. Returns
    /// `ResponseData::RecordExport`.
    ExportRecords {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        filter: RecordFilterData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachments_dir: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// The edition: Newsletters' items in three bands (since your last visit,
    /// earlier, fading), ranked inside by how much you read each source,
    /// plus Later and the sources. Items past their source's window are
    /// marked done in Newsletters on the way (never archived at the provider).
    /// `mark_visit` records that Newsletters was opened, so the next visit's
    /// "since you were last here" starts from this one. Returns
    /// `ResponseData::ReadingEdition`.
    GetReadingEdition {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default)]
        mark_visit: bool,
    },
    /// One item as the reader shows it: the issue as reader text, the
    /// saved article, highlights and minutes left. Local only: it never
    /// fetches. Returns `ResponseData::ReadingItem`.
    GetReadingItem {
        item_key: String,
    },
    /// Put items on Later (`later: true`, which also answers "Still want
    /// it?" with keep) or take them off. A link put on Later has its article
    /// fetched by the client with `FetchArticle`, so it reads offline.
    /// Returns `ResponseData::ReadingLater`.
    SetReadingLater {
        item_keys: Vec<String>,
        #[serde(default = "default_true")]
        later: bool,
        #[serde(default)]
        dry_run: bool,
    },
    /// Local engagement for ranking and unsubscribe evidence: opened,
    /// seconds read, how far. Never leaves the machine; with
    /// `MXR_ACTIVITY=off` nothing is written. Returns
    /// `ResponseData::ReadingEngagement`.
    RecordReadingEngagement {
        item_key: String,
        #[serde(default)]
        opened: bool,
        /// Time spent reading since the last report, in milliseconds.
        #[serde(default)]
        dwell_ms: u64,
        /// How far down the item, 0 to 1. Only ever moves forward.
        #[serde(default)]
        progress: f64,
    },
    /// Fetch and save the article an item links to, contacting the link's
    /// site (and any site it redirects to). Only ever on an explicit
    /// request; private addresses, redirects into them and pages over the
    /// size cap are refused. A saved copy is served unless `refresh`.
    /// Returns `ResponseData::ReadingArticle`.
    FetchArticle {
        item_key: String,
        #[serde(default)]
        refresh: bool,
    },
    /// Save a passage from an item, with an optional note. Highlights are
    /// found by search and exported with `ExportReadingHighlights`. Returns
    /// `ResponseData::ReadingHighlight`.
    SaveHighlight {
        item_key: String,
        quote: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// `issue` (default) or `article`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<String>,
        /// The paragraph it was selected in (0-based, in the view's own
        /// paragraph list), so it marks that passage and not the first
        /// match. Absent: the first match.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        paragraph: Option<u32>,
    },
    /// Change a highlight's note. An empty note (after trimming) clears it;
    /// the field is required, so a missing or null note is an error rather
    /// than a quiet clear. Refused for a highlight made elsewhere
    /// (`origin` other than `mxr`, such as Marginalia's). `dry_run` names
    /// the highlight it would change without changing it. The real run
    /// returns a `mutation_id` for `UndoMutation`, which brings the old
    /// note back. Returns `ResponseData::ReadingHighlightChanged`.
    UpdateHighlight {
        highlight_id: String,
        note: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Remove a highlight. Refused for one made elsewhere, as for
    /// `UpdateHighlight`. `dry_run` names the highlight it would remove
    /// without removing it, by the same lookup. The real run returns a
    /// `mutation_id` for `UndoMutation`, which puts it back. Returns
    /// `ResponseData::ReadingHighlightChanged`.
    RemoveHighlight {
        highlight_id: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Every highlight, oldest first, with the same as one Markdown
    /// document. Returns `ResponseData::ReadingHighlights`.
    ExportReadingHighlights {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// Per-source reading settings: show the sender's own layout (`R`), or
    /// stop offering to unsubscribe. Returns `ResponseData::ReadingSource`.
    SetReadingSource {
        account_id: AccountId,
        sender_email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        original_layout: Option<bool>,
        #[serde(default)]
        dismiss_unsubscribe_offer: bool,
    },
    /// Whether Marginalia is connected, and where. Returns
    /// `ResponseData::MarginaliaStatus`.
    GetMarginaliaStatus,
    /// Connect Marginalia with its site and a personal token, checked with
    /// Marginalia before it is saved, or disconnect with `None`. The token
    /// goes to the secrets file, the site to config. Returns
    /// `ResponseData::MarginaliaStatus`.
    SetMarginaliaConnection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connection: Option<MarginaliaConnectionData>,
    },
    /// Send an item to Marginalia: the saved article when there is one
    /// (fetching a digest link's first), else the issue. An item sent
    /// before isn't sent again. `dry_run` names what would be sent and
    /// where, and contacts nothing. Returns `ResponseData::MarginaliaSend`.
    SendReadingToMarginalia {
        item_key: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Read back the highlights made in Marginalia on one sent item, or on
    /// every sent item: new ones are added, ones deleted there are
    /// removed, and highlights made in mxr are never touched. Returns
    /// `ResponseData::MarginaliaSync`.
    SyncMarginaliaHighlights {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_key: Option<String>,
    },
    /// Whether the assistant can run and on which model. Returns
    /// `ResponseData::AssistantAvailability`.
    GetAssistantAvailability,
    /// The models the assistant can be set to and the one it uses now.
    /// Returns `ResponseData::AssistantModels`.
    GetAssistantModels,
    /// The models available to compose under its own routing and privacy policy.
    /// Returns `ResponseData::ComposeModels`.
    GetComposeModels,
    /// Set the model the assistant's next turn uses, for every conversation.
    /// Refused for a model that isn't in the list, has no key, or would send
    /// mail off this machine without `llm.allow_cloud_relationship_data`.
    /// With `dry_run` nothing is written. Returns
    /// `ResponseData::AssistantModelChange`.
    SetAssistantModel {
        model: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Send the user's message, starting a conversation when
    /// `conversation_id` is `None`. Returns as soon as the turn starts, with
    /// the conversation `running`; `AssistantUpdated` events follow until it
    /// settles. Calls still waiting for the user are declined first. Returns
    /// `ResponseData::AssistantConversation`.
    AssistantSend {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation_id: Option<String>,
        message: String,
        #[serde(default)]
        context: AssistantViewContextData,
    },
    /// Approve, reject or answer waiting calls. Approving runs exactly the
    /// call that was shown. The turn continues once nothing waits. Returns
    /// `ResponseData::AssistantConversation`.
    AssistantDecide {
        conversation_id: String,
        decisions: Vec<AssistantDecisionData>,
    },
    /// Stop a running turn. Calls not yet run are recorded as cancelled.
    /// Returns `ResponseData::AssistantConversation`.
    AssistantCancel {
        conversation_id: String,
    },
    /// Let reversible changes run without asking in this conversation, or
    /// stop. Sending, deleting, trash, spam and rules always ask. Returns
    /// `ResponseData::AssistantConversation`.
    SetAssistantAutoApprove {
        conversation_id: String,
        enabled: bool,
    },
    /// Most recently active first. Returns
    /// `ResponseData::AssistantConversations`.
    ListAssistantConversations {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// Returns `ResponseData::AssistantConversation`.
    GetAssistantConversation {
        conversation_id: String,
    },
    /// Every row a step's stored result lists, up to 500, for a client that
    /// shows the rest of a step's "and N more". A call id can repeat across
    /// a conversation, so `seq` names the assistant message that declared
    /// the call (the step's `seq`). An unknown conversation or step is an
    /// error; a step with no stored result has no rows. Returns
    /// `ResponseData::AssistantStepRows`.
    GetAssistantStepRows {
        conversation_id: String,
        call_id: String,
        seq: i64,
    },
    /// Delete a conversation and its transcript; `dry_run` says what would
    /// go. A running turn must be stopped first. Returns
    /// `ResponseData::AssistantDelete`.
    DeleteAssistantConversation {
        conversation_id: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// One-time codes from mail received in the last day, at most `limit`
    /// (default 10): the current ones first, then expired ones, each newest
    /// first. Found by rules in the subject and body, any folder but
    /// Trash and Spam. Read only. Returns `ResponseData::OneTimeCodes`.
    ListOneTimeCodes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// The Notices briefing (blueprint 22, phase 4): everything that
    /// arrived by the cut (`cut`, else the latest one) and wasn't let go,
    /// one line per source in Needs a look, Changed and Routine, plus what
    /// arrived since. Rules only; deltas are computed, never written by a
    /// model. `mark_seen` records that Notices was opened, so the expired
    /// count starts again and the mute question counts as asked;
    /// `expired` lists every update past its window. Returns
    /// `ResponseData::UpdatesDigest`.
    GetUpdatesDigest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut: Option<chrono::DateTime<chrono::Utc>>,
        #[serde(default)]
        mark_seen: bool,
        #[serde(default)]
        expired: bool,
    },
    /// Let go of a digest: every update in the cut leaves Notices, shown or
    /// hidden by tuning or expiry, and nothing that arrived after it. A
    /// thread no other mode holds is archived at the provider when
    /// `modes.archive_on_last_done` is on. `source_key` lets go of one
    /// source only, and `line_id` narrows that to one line of the digest:
    /// the emails in its `message_ids`. `dry_run` returns the same selection; pass its
    /// `selection_token` back and the run refuses if the cut changed in
    /// between. Returns `ResponseData::UpdatesLetGo`.
    LetGoDigest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut: Option<chrono::DateTime<chrono::Utc>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection_token: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Tune a source: every digest, changes only, muted, or breakthrough
    /// (every message at the top of Needs a look with a suggested to-do). `source` is a source key
    /// ("github.com/acme/api") or a sender address. Returns
    /// `ResponseData::UpdateSource`.
    SetUpdateSource {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        source: String,
        setting: UpdateSourceSettingData,
        #[serde(default)]
        dry_run: bool,
    },
    /// A place (Newsletters or Notices): inbox mail of that kind grouped by
    /// sender, newest bundle first, each with the reason it is there.
    /// `account_id: None` covers every enabled account.
    ListPlace {
        place: MailPlaceData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        /// Only this sender's bundle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_email: Option<String>,
        /// Bundles per page.
        #[serde(default = "default_place_limit")]
        limit: u32,
        #[serde(default)]
        offset: u32,
        /// Messages listed per bundle; counts always cover the whole bundle.
        #[serde(default = "default_place_messages_per_bundle")]
        messages_per_bundle: u32,
        /// Messages to skip in each bundle, for paging through one
        /// sender's mail (pinned messages list first).
        #[serde(default)]
        message_offset: u32,
    },
    /// Why one message is where it is: its kind, rule and reason.
    GetMessageKind {
        message_id: MessageId,
    },
    /// Move a sender to a kind for this and all future mail, or with
    /// `kind: None` return it to automatic. Stored as the sender's screener
    /// decision (People: allow, Newsletters: feed, Notices: paper_trail,
    /// Screened out: deny).
    SetSenderKind {
        account_id: AccountId,
        sender_email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<SenderKindData>,
    },
    /// Pin or unpin messages: a pinned message stays put when its bundle
    /// or place is swept. Local to this machine.
    PinMessages {
        message_ids: Vec<MessageId>,
        pinned: bool,
    },
    /// Archive every unpinned message in a place, or in one sender's bundle.
    /// `dry_run` returns what would be archived and a `preview_token`. The
    /// real sweep needs that token and archives only what the preview
    /// listed that is still in the place and still unpinned, never mail
    /// that arrived or moved in since, as an undoable archive job.
    SweepPlace {
        place: MailPlaceData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_email: Option<String>,
        #[serde(default)]
        dry_run: bool,
        /// From the dry run; required when `dry_run` is false.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview_token: Option<String>,
    },
    /// The desk's Done: nothing for me to do here, put it away. You owe and
    /// New from people rows are archived, marked read and kept off the desk
    /// until someone writes in the conversation again; Waiting on rows are
    /// marked read and done waiting; a Due promise is resolved and its
    /// conversation marked read. `dry_run` returns the same plan per item
    /// without changing anything. The real run returns one `mutation_id`
    /// for `UndoMutation`, which puts messages, dismissals and promises
    /// back as they were. Returns `ResponseData::DeskItemsResolved`.
    ResolveDeskItems {
        items: Vec<DeskDoneItemData>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Gists for list rows, many conversations at once. Returns the cached
    /// gists that still match each conversation at once, without calling a
    /// model. With `generate`, conversations from people that have none are
    /// queued for a background writer, in the order given (put the rows on
    /// screen first); each gist arrives as `DaemonEvent::ThreadGistReady`.
    /// With `automated`, conversations from automated senders (receipts,
    /// alerts: what Notices shows) are queued too, and written with the
    /// notification prompt. A newer request goes ahead of older ones, and
    /// asking again for a queued conversation never queues it twice. At
    /// most 100 ids. Returns `ResponseData::ThreadGists`.
    GetThreadGists {
        thread_ids: Vec<ThreadId>,
        #[serde(default)]
        generate: bool,
        #[serde(default)]
        automated: bool,
    },
    /// Reply later, or wait, until `until`, per conversation by who wrote
    /// last: when they did, reply later (off the desk and out of the reply
    /// queue until then, back in both at the time); when you did, bring it
    /// back if nobody replies (off Waiting on until then; at the time,
    /// unless someone replied, back on Waiting on and in the reply queue).
    /// `until` is the instant the client previewed, never a phrase, and
    /// must be in the future. `dry_run` returns the same plan without
    /// changing anything. The real run returns one `mutation_id` for
    /// `UndoMutation`, which puts the flags and reminders back as they
    /// were. Returns `ResponseData::ThreadsDeferred`.
    DeferThreads {
        thread_ids: Vec<ThreadId>,
        until: chrono::DateTime<chrono::Utc>,
        #[serde(default)]
        dry_run: bool,
    },
}

impl Request {
    /// Retained compose/recovery commands must never follow a new daemon owner.
    pub fn requires_workspace_owner(&self) -> bool {
        matches!(
            self,
            Self::PreviewDraft { .. }
                | Self::SaveDraft { .. }
                | Self::UpdateDraft { .. }
                | Self::EnsureReplyDraft { .. }
                | Self::SetReplyDraftAudience { .. }
                | Self::SaveDraftToServer { .. }
                | Self::RetryDraftSync { .. }
                | Self::ResolveDraftConflict { .. }
                | Self::ListDraftSyncStatuses { .. }
                | Self::GetDraftSyncStatus { .. }
                | Self::DeleteDraft { .. }
                | Self::GetDraft { .. }
                | Self::GetSendOutcome { .. }
                | Self::RecoverSendOutcome { .. }
                | Self::SuggestCollaborators { .. }
                | Self::ExtractDraftCommitments { .. }
                | Self::CheckDraftSafety { .. }
                | Self::SendDraft { .. }
                | Self::SendStoredDraft { .. }
                | Self::ScheduleSend { .. }
                | Self::CancelScheduledSend { .. }
                | Self::ResetOrphanedDraft { .. }
                | Self::PreviewDraftAttachment { .. }
                | Self::BeginDraftAttachment { .. }
                | Self::WriteDraftAttachmentChunk { .. }
                | Self::FinalizeDraftAttachment { .. }
                | Self::ActivateRecovery { .. }
                | Self::PrepareRecoveredDraft { .. }
        )
    }

    /// Convenience constructor — correlation id omitted (clients add when tracking optimism).
    pub fn mutation(command: MutationCommand) -> Self {
        Self::Mutation {
            mutation: command,
            client_correlation_id: None,
        }
    }

    pub fn start_mutation_job(command: MutationCommand) -> Self {
        Self::StartMutationJob {
            mutation: command,
            client_correlation_id: None,
        }
    }

    pub const fn category(&self) -> IpcCategory {
        match self {
            Self::ListEnvelopes { .. }
            | Self::ListEnvelopesByIds { .. }
            | Self::PlanUnsubscribe { .. }
            | Self::GetEnvelope { .. }
            | Self::GetBody { .. }
            | Self::GetInvite { .. }
            | Self::ListInvites { .. }
            | Self::ListCalendarEvents { .. }
            | Self::ExportCalendarIcs { .. }
            | Self::GetCalDavStatus
            | Self::ListCalDavEvents { .. }
            | Self::SetCalDavConnection { .. }
            | Self::PushCalendarEventCalDav { .. }
            | Self::DeleteCalendarEventCalDav { .. }
            | Self::BackfillCalendarInvites { .. }
            | Self::RespondInvite { .. }
            | Self::PrepareInviteResponse { .. }
            | Self::MarkInviteAnswered { .. }
            | Self::GetHtmlImageAssets { .. }
            | Self::ReadInlineImage { .. }
            | Self::DownloadAttachment { .. }
            | Self::GetAttachmentTransferMetadata { .. }
            | Self::ReadAttachmentChunk { .. }
            | Self::PreviewDraftAttachment { .. }
            | Self::BeginDraftAttachment { .. }
            | Self::WriteDraftAttachmentChunk { .. }
            | Self::FinalizeDraftAttachment { .. }
            | Self::OpenAttachment { .. }
            | Self::ListBodies { .. }
            | Self::GetThread { .. }
            | Self::ListThreads { .. }
            | Self::ListLabels { .. }
            | Self::SystemMailboxCounts { .. }
            | Self::CreateLabel { .. }
            | Self::DeleteLabel { .. }
            | Self::RenameLabel { .. }
            | Self::ListCategories { .. }
            | Self::ListCategoryMessages { .. }
            | Self::GetCategoryMemberships { .. }
            | Self::PreviewCategoryName { .. }
            | Self::CreateCategory { .. }
            | Self::RenameCategory { .. }
            | Self::PreviewCategoryMembership { .. }
            | Self::ApplyCategoryMembership { .. }
            | Self::PreviewDeleteCategory { .. }
            | Self::DeleteCategory { .. }
            | Self::UndoCategoryMembership { .. }
            | Self::Search { .. }
            | Self::SyncNow { .. }
            | Self::PreviewSyncAll
            | Self::SyncAll
            | Self::GetSyncStatus { .. }
            | Self::GetFreshness { .. }
            | Self::SetFlags { .. }
            | Self::SetKeywords { .. }
            | Self::Count { .. }
            | Self::SearchAggregation { .. }
            | Self::GetHeaders { .. }
            | Self::ListRuleHistory { .. }
            | Self::Mutation { .. }
            | Self::StartMutationJob { .. }
            | Self::PreviewSelection { .. }
            | Self::StartSelectionJob { .. }
            | Self::GetArchiveWorkspace
            | Self::GetRecoveryStatus
            | Self::ActivateRecovery { .. }
            | Self::PrepareRecoveredDraft { .. }
            | Self::PreviewArchive { .. }
            | Self::SubmitArchive { .. }
            | Self::GetArchiveOperation { .. }
            | Self::ListJobs
            | Self::GetJob { .. }
            | Self::UndoMutation { .. }
            | Self::UndoPreview { .. }
            | Self::Unsubscribe { .. }
            | Self::UnsubscribePurge { .. }
            | Self::CommitUnsubscribePreview { .. }
            | Self::Snooze { .. }
            | Self::Unsnooze { .. }
            | Self::ListSnoozed
            | Self::SetReplyLater { .. }
            | Self::ListReplyQueue
            | Self::SetAutoReminder { .. }
            | Self::CancelAutoReminder { .. }
            | Self::ScheduleSend { .. }
            | Self::CancelScheduledSend { .. }
            | Self::ListScheduledSends { .. }
            | Self::ListSnippets
            | Self::SetSnippet { .. }
            | Self::DeleteSnippet { .. }
            | Self::ListDeliveries { .. }
            | Self::GetDelivery { .. }
            | Self::ResolveDelivery { .. }
            | Self::DismissDelivery { .. }
            | Self::ReopenDelivery { .. }
            | Self::ScanDeliveries { .. }
            | Self::ListSignatures
            | Self::ListSignatureDefaults
            | Self::SetSignature { .. }
            | Self::DeleteSignature { .. }
            | Self::SetSignatureDefault { .. }
            | Self::ClearSignatureDefault { .. }
            | Self::ResolveSignature { .. }
            | Self::GetSenderProfile { .. }
            | Self::ListSenders { .. }
            | Self::GetRelationshipProfile { .. }
            | Self::RebuildRelationshipProfile { .. }
            | Self::RebuildRelationshipProfiles { .. }
            | Self::ListCommitments { .. }
            | Self::ResolveCommitment { .. }
            | Self::ReopenCommitment { .. }
            | Self::GetUserVoice { .. }
            | Self::RebuildUserVoice { .. }
            | Self::HumanizerScore { .. }
            | Self::HumanizerRewrite { .. }
            | Self::ListScreenerQueue { .. }
            | Self::ListScreenerDecisions { .. }
            | Self::SetScreenerDecision { .. }
            | Self::ClearScreenerDecision { .. }
            | Self::SummarizeThread { .. }
            | Self::TriageSearch { .. }
            | Self::DraftCompose { .. }
            | Self::DraftRefine { .. }
            | Self::ComposeAssist { .. }
            | Self::ApplyComposeProposal { .. }
            | Self::DraftEval { .. }
            | Self::DraftEvalQuick
            | Self::ClassifyReport { .. }
            | Self::ClassifyCompare { .. }
            | Self::ClassifyEval { .. }
            | Self::PrepareReply { .. }
            | Self::EnsureReplyDraft { .. }
            | Self::SetReplyDraftAudience { .. }
            | Self::PrepareForward { .. }
            | Self::SendDraft { .. }
            | Self::GetSendOutcome { .. }
            | Self::RecoverSendOutcome { .. }
            | Self::SaveDraft { .. }
            | Self::SendStoredDraft { .. }
            | Self::CheckDraftSafety { .. }
            | Self::ExtractDraftCommitments { .. }
            | Self::ListOwedReplies { .. }
            | Self::GetDesk { .. }
            | Self::DismissDeskThreads { .. }
            | Self::RestoreDeskThreads { .. }
            | Self::ResolveDeskItems { .. }
            | Self::ListPlace { .. }
            | Self::GetMessageKind { .. }
            | Self::SetSenderKind { .. }
            | Self::PinMessages { .. }
            | Self::SweepPlace { .. }
            | Self::ArchiveAsk { .. }
            | Self::ListDecisionLog { .. }
            | Self::GetDecision { .. }
            | Self::RebuildDecisionLog { .. }
            | Self::SendTimeRecommendation { .. }
            | Self::WatchCadence { .. }
            | Self::UnwatchCadence { .. }
            | Self::ListCadenceWatch { .. }
            | Self::ListCadenceDrift { .. }
            | Self::GetThreadBriefing { .. }
            | Self::GetThreadContext { .. }
            | Self::GetThreadGist { .. }
            | Self::GetThreadGists { .. }
            | Self::DeferThreads { .. }
            | Self::DetectPromises { .. }
            | Self::RecordPromise { .. }
            | Self::GetTodoRunway { .. }
            | Self::GetMicrosoftTodoStatus
            | Self::SendTodoToMicrosoft { .. }
            | Self::SyncMicrosoftTodos { .. }
            | Self::ListTodos { .. }
            | Self::GetTodo { .. }
            | Self::GetTodoPaymentDetails { .. }
            | Self::SetTodoState { .. }
            | Self::CorrectTodo { .. }
            | Self::UndoTodoCorrection { .. }
            | Self::ResolveTodoSuggestion { .. }
            | Self::ScheduleTodo { .. }
            | Self::UpdateTodo { .. }
            | Self::CreateTodo { .. }
            | Self::GetTodoCatchup { .. }
            | Self::SetTodoCatchup { .. }
            | Self::GetModeGuide { .. }
            | Self::SetHintSeen { .. }
            | Self::SetModeRowSeen { .. }
            | Self::GetNow { .. }
            | Self::GetRail { .. }
            | Self::GetModeMembership { .. }
            | Self::GetThreadPreviews { .. }
            | Self::SetModeDone { .. }
            | Self::DismissImportance { .. }
            | Self::GetArrivals { .. }
            | Self::ListArrivals { .. }
            | Self::GetArrivalModes { .. }
            | Self::MoveMessage { .. }
            | Self::UndoMove { .. }
            | Self::ListCorrections { .. }
            | Self::ListMessages { .. }
            | Self::GetPerson { .. }
            | Self::AckMessage { .. }
            | Self::MergePeople { .. }
            | Self::SplitPerson { .. }
            | Self::ListMergeSuggestions { .. }
            | Self::ListRecords { .. }
            | Self::ListRecordSubscriptions { .. }
            | Self::GetRecord { .. }
            | Self::AnswerFromRecords { .. }
            | Self::SetRecordField { .. }
            | Self::DismissRecord { .. }
            | Self::FileRecord { .. }
            | Self::SetRecordSender { .. }
            | Self::ExportRecords { .. }
            | Self::GetReadingEdition { .. }
            | Self::GetReadingItem { .. }
            | Self::SetReadingLater { .. }
            | Self::RecordReadingEngagement { .. }
            | Self::FetchArticle { .. }
            | Self::SaveHighlight { .. }
            | Self::UpdateHighlight { .. }
            | Self::RemoveHighlight { .. }
            | Self::ExportReadingHighlights { .. }
            | Self::SetReadingSource { .. }
            | Self::GetMarginaliaStatus
            | Self::SetMarginaliaConnection { .. }
            | Self::SendReadingToMarginalia { .. }
            | Self::SyncMarginaliaHighlights { .. }
            | Self::GetAssistantAvailability
            | Self::GetAssistantModels
            | Self::GetComposeModels
            | Self::SetAssistantModel { .. }
            | Self::AssistantSend { .. }
            | Self::AssistantDecide { .. }
            | Self::AssistantCancel { .. }
            | Self::SetAssistantAutoApprove { .. }
            | Self::ListAssistantConversations { .. }
            | Self::GetAssistantConversation { .. }
            | Self::GetAssistantStepRows { .. }
            | Self::DeleteAssistantConversation { .. }
            | Self::ListOneTimeCodes { .. }
            | Self::GetUpdatesDigest { .. }
            | Self::LetGoDigest { .. }
            | Self::SetUpdateSource { .. }
            | Self::GetRecipientBriefing { .. }
            | Self::SuggestCollaborators { .. }
            | Self::FindExpert { .. }
            | Self::ExplainEntity { .. }
            | Self::DeleteDraft { .. }
            | Self::GetDraft { .. }
            | Self::UpdateDraft { .. }
            | Self::SaveDraftToServer { .. }
            | Self::ListDrafts
            | Self::ListDraftSyncStatuses { .. }
            | Self::GetDraftSyncStatus { .. }
            | Self::RetryDraftSync { .. }
            | Self::ResolveDraftConflict { .. }
            | Self::ListOrphanedDrafts
            | Self::ResetOrphanedDraft { .. }
            | Self::ExportThread { .. }
            | Self::ExportSearch { .. } => IpcCategory::CoreMail,
            Self::ListAccounts
            | Self::ListAccountsConfig
            | Self::AuthorizeAccountConfig { .. }
            | Self::StartAuthSession { .. }
            | Self::GetAuthSession { .. }
            | Self::CancelAuthSession { .. }
            | Self::CompleteAuthSession { .. }
            | Self::UpsertAccountConfig { .. }
            | Self::SetAccountIdentity { .. }
            | Self::SetDefaultAccount { .. }
            | Self::TestAccountConfig { .. }
            | Self::DiscoverAccountSettings { .. }
            | Self::ListCompanionApps
            | Self::InstallCompanionApp { .. }
            | Self::DisableAccountConfig { .. }
            | Self::RemoveAccountConfig { .. }
            | Self::RepairAccountConfig { .. }
            | Self::RuleCategories { .. }
            | Self::ExplainCategoryMembership { .. }
            | Self::RuleTreatment { .. }
            | Self::ListRules
            | Self::GetRule { .. }
            | Self::GetRuleForm { .. }
            | Self::UpsertRule { .. }
            | Self::UpsertRuleForm { .. }
            | Self::DeleteRule { .. }
            | Self::DryRunRules { .. }
            | Self::ListSavedSearches
            | Self::ListSavedSearchUnreadCounts
            | Self::ListSubscriptions { .. }
            | Self::ListStorageBreakdown { .. }
            | Self::ListLargestMessages { .. }
            | Self::Wrapped { .. }
            | Self::ListStaleThreads { .. }
            | Self::ListContactAsymmetry { .. }
            | Self::ListContactDecay { .. }
            | Self::RefreshContacts
            | Self::RebuildAnalytics
            | Self::RecomputeLinkCounts
            | Self::CompactStore { .. }
            | Self::ListResponseTime { .. }
            | Self::ListAccountAddresses { .. }
            | Self::AddAccountAddress { .. }
            | Self::RemoveAccountAddress { .. }
            | Self::SetPrimaryAccountAddress { .. }
            | Self::ResolveSendFrom { .. }
            | Self::GetLlmStatus
            | Self::GetLlmConfig
            | Self::UpdateLlmConfig { .. }
            | Self::ReloadLlmConfig
            | Self::SetLlmKey { .. }
            | Self::RemoveLlmKey { .. }
            | Self::GetNotificationChimes
            | Self::UpdateNotificationChimes { .. }
            | Self::PatchNotificationChimes { .. }
            | Self::PreviewNotificationChime { .. }
            | Self::GetSemanticStatus
            | Self::EnableSemantic { .. }
            | Self::InstallSemanticProfile { .. }
            | Self::UseSemanticProfile { .. }
            | Self::ReindexSemantic { .. }
            | Self::BackfillSemantic
            | Self::CreateSavedSearch { .. }
            | Self::DeleteSavedSearch { .. }
            | Self::UpdateSavedSearch { .. }
            | Self::RunSavedSearch { .. }
            | Self::ResolveTime { .. }
            | Self::GetKeymap
            | Self::UpdateKeys { .. } => IpcCategory::MxrPlatform,
            Self::PreviewDraft { .. }
            | Self::RemoteRead { .. }
            | Self::GetRemoteReady
            | Self::RemoteAuthority { .. }
            | Self::ListEvents { .. }
            | Self::GetLogs { .. }
            | Self::GetDoctorReport
            | Self::GenerateBugReport { .. }
            | Self::GetStatus
            | Self::GetDaemonIdentity
            | Self::GetEventChanges { .. }
            | Self::Ping
            | Self::Shutdown
            | Self::DeclareClient { .. }
            | Self::RestrictToLocalReads
            | Self::Authenticate { .. }
            | Self::ListActivity { .. }
            | Self::CountActivity { .. }
            | Self::ActivityStats { .. }
            | Self::ExportActivity { .. }
            | Self::RedactActivity { .. }
            | Self::PruneActivity { .. }
            | Self::PauseActivity { .. }
            | Self::ResumeActivity
            | Self::ListSavedActivityFilters
            | Self::GetSavedActivityFilter { .. }
            | Self::UpsertSavedActivityFilter { .. }
            | Self::DeleteSavedActivityFilter { .. }
            | Self::ListEventCategories
            | Self::CountEvents { .. } => IpcCategory::AdminMaintenance,
        }
    }
}

/// Mutation commands for modifying messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "mutation")]
pub enum MutationCommand {
    Archive {
        message_ids: Vec<MessageId>,
    },
    ReadAndArchive {
        message_ids: Vec<MessageId>,
    },
    Trash {
        message_ids: Vec<MessageId>,
    },
    Spam {
        message_ids: Vec<MessageId>,
    },
    Star {
        message_ids: Vec<MessageId>,
        starred: bool,
    },
    SetRead {
        message_ids: Vec<MessageId>,
        read: bool,
    },
    ModifyLabels {
        message_ids: Vec<MessageId>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    Move {
        message_ids: Vec<MessageId>,
        target_label: String,
    },
    Route {
        message_ids: Vec<MessageId>,
        to_label: String,
        from_queue_label: String,
        #[serde(default)]
        archive: bool,
        #[serde(default)]
        dry_run: bool,
    },
}

pub const MAX_CACHED_QUOTE_BYTES: usize = 64 * 1024;

/// Reply context returned by PrepareReply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReplyContext {
    pub account_id: AccountId,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub reply_to: String,
    pub cc: String,
    pub subject: String,
    pub from: String,
    pub thread_context: String,
    /// Provider-native thread hint (e.g. Gmail thread id). None for IMAP.
    #[serde(default)]
    pub thread_id: Option<String>,
}

/// Forward context returned by PrepareForward.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ForwardContext {
    pub account_id: AccountId,
    pub subject: String,
    pub from: String,
    pub forwarded_content: String,
    #[serde(default)]
    pub source: Option<mxr_core::ForwardSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountMutationResultData {
    pub account_id: AccountId,
    pub account_name: String,
    pub succeeded: u32,
    pub skipped: u32,
    pub failed: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MutationResultData {
    pub requested: u32,
    pub succeeded: u32,
    pub skipped: u32,
    pub failed: u32,
    pub accounts: Vec<AccountMutationResultData>,
    /// Set by undoable mutations (Archive / Trash / Spam / SetRead /
    /// ReadAndArchive). Identifies a row in the daemon's
    /// `mutation_undo_log` that the client can reference via
    /// `Request::UndoMutation` for ~60s after the mutation lands.
    /// `None` for non-undoable mutations (Star, ModifyLabels, Move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_id: Option<String>,
    /// True when an undoable mutation succeeded but persisting its undo
    /// entry failed, so `mutation_id` is `None` even though undo was
    /// expected. Lets clients distinguish "no undo by design" from "undo
    /// was lost" and warn the user instead of silently dropping it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undo_unavailable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum JobStatusData {
    Queued,
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct JobProgressData {
    pub total: u32,
    pub completed: u32,
    pub succeeded: u32,
    pub skipped: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct JobData {
    pub job_id: String,
    pub kind: String,
    pub status: JobStatusData,
    pub progress: JobProgressData,
    #[serde(default)]
    pub undo_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<MutationResultData>,
    /// The selection a `StartSelectionJob` ran over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<SelectionData>,
    /// The first messages that failed, with why (at most 50); the exact total
    /// is in `progress.failed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<JobFailureData>,
    /// Unix milliseconds. Set while the job waits out a provider rate limit;
    /// it resumes by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_until: Option<i64>,
    /// What a selection job does to its messages, with `message_ids` empty.
    /// A repeated start under the same job id must name the same action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<MutationCommand>,
    /// How many undo ids the job holds. `ListJobs` carries none; `GetJob`
    /// carries them all, since clients undo a job's chunks from that list. A
    /// selection job (`StartSelectionJob`) has none: it cannot be undone.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub undo_id_count: u32,
    /// How many failure records the job holds. `ListJobs` leaves `failures`
    /// (and `undo_ids`) empty and says how many there are here; `GetJob`
    /// carries them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failure_count: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// What `UndoMutation` would reverse, read from the undo entry without
/// changing it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UndoPreview {
    pub mutation_id: String,
    /// The mutation's kind, snake_case (`archive`, `labels`, `desk_done`).
    pub kind: String,
    /// The messages the undo restores, in the order the undo entry holds them.
    pub targets: Vec<UndoPreviewTarget>,
    /// True when the undo also puts back local state beyond messages: a desk
    /// Done's dismissals, promises, reminders or highlights.
    pub restores_desk_state: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UndoPreviewTarget {
    pub message_id: MessageId,
    pub account_id: AccountId,
    /// False when the message is gone from the local store, so the real undo
    /// cannot restore it.
    pub in_local_store: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UnsubscribePurgeStatusData {
    Preview,
    Unsubscribed,
    NoMethod,
    ArchiveOnly,
    Failed,
    /// The sender's unsubscribe page is for the caller to open on its own
    /// device. `open_url` carries it. A remote caller gets this, so the host
    /// does not open a browser on the host computer.
    OpenPage,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnsubscribePurgeResultData {
    pub address: String,
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    pub dry_run: bool,
    pub method: UnsubscribeMethod,
    pub status: UnsubscribePurgeStatusData,
    pub message_count: u32,
    pub archived_count: u32,
    #[serde(default)]
    pub message_ids: Vec<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A dry run's token: pass it back to commit exactly this preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_token: Option<String>,
    /// The sender's unsubscribe page, for a remote caller to open on its own
    /// device. Set on a remote caller's preview and on an `OpenPage` commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
}

/// What `PlanUnsubscribe` will send for an address. An address sends at most
/// one request: from the newest message that has a usable method.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnsubscribePlanData {
    /// Messages the address matched that still exist.
    #[serde(default)]
    pub matched_messages: u32,
    /// The one request to send. `None` when no matched message has a usable
    /// method, or when the chosen message already has a receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<UnsubscribePlanRequestData>,
    /// True when the chosen message already has a confirmed receipt, so the
    /// sender is not sent another request.
    #[serde(default)]
    pub already_unsubscribed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnsubscribePlanRequestData {
    /// The message whose List-Unsubscribe header the request uses.
    pub message_id: MessageId,
    pub method: UnsubscribeMethod,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "status")]
#[expect(
    clippy::large_enum_variant,
    reason = "IPC response shape is serialized directly; boxing would not change the wire shape but would add client-side allocation churn"
)]
/// The daemon's reply to a [`Request`], correlated by [`IpcMessage::id`].
///
/// Either `Ok` wrapping a [`ResponseData`] payload, or `Error` with a
/// human-readable message plus a machine-readable [`IpcErrorKind`] so
/// clients can branch on failure class instead of parsing strings.
pub enum Response {
    Ok {
        data: ResponseData,
    },
    Error {
        message: String,
        #[serde(default)]
        kind: IpcErrorKind,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        code: String,
        #[serde(default)]
        retryable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<serde_json::Value>,
    },
}

impl Response {
    pub fn error(message: impl Into<String>) -> Self {
        let message = message.into();
        Self::Error {
            kind: classify_error_kind(&message),
            code: classify_error_code(&message).to_string(),
            retryable: error_looks_retryable(&message),
            details: None,
            message,
        }
    }

    /// Construct an `Error` response with an explicitly-known `IpcErrorKind`,
    /// bypassing the substring-based classifier. Prefer this when the handler
    /// already knows the error category — e.g. when mapping a typed `MxrError`.
    pub fn error_kinded(message: impl Into<String>, kind: IpcErrorKind) -> Self {
        Self::Error {
            kind,
            code: kind.as_code().to_string(),
            retryable: kind.is_retryable(),
            details: None,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum IpcErrorKind {
    InvalidRequest,
    NotFound,
    Auth,
    Policy,
    Provider,
    RateLimited,
    Store,
    Unsupported,
    #[default]
    Internal,
}

impl IpcErrorKind {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::NotFound => "not_found",
            Self::Auth => "auth",
            Self::Policy => "policy",
            Self::Provider => "provider",
            Self::RateLimited => "rate_limited",
            Self::Store => "store",
            Self::Unsupported => "unsupported",
            Self::Internal => "internal",
        }
    }

    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Provider | Self::RateLimited)
    }
}

fn classify_error_kind(message: &str) -> IpcErrorKind {
    let lower = message.to_ascii_lowercase();
    if lower.contains("not found") {
        IpcErrorKind::NotFound
    } else if lower.contains("rate limit") {
        IpcErrorKind::RateLimited
    } else if lower.contains("unauthorized") || lower.contains("auth") || lower.contains("oauth") {
        IpcErrorKind::Auth
    } else if lower.contains("safety policy") {
        IpcErrorKind::Policy
    } else if lower.contains("unsupported") || lower.contains("not supported") {
        IpcErrorKind::Unsupported
    } else if lower.contains("provider") || lower.contains("imap") || lower.contains("gmail") {
        IpcErrorKind::Provider
    } else if lower.contains("sqlite") || lower.contains("database") || lower.contains("store") {
        IpcErrorKind::Store
    } else if lower.contains("invalid") || lower.contains("expected") {
        IpcErrorKind::InvalidRequest
    } else {
        IpcErrorKind::Internal
    }
}

fn classify_error_code(message: &str) -> &'static str {
    classify_error_kind(message).as_code()
}

fn error_looks_retryable(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("timeout")
        || lower.contains("temporar")
        || lower.contains("rate limit")
        || lower.contains("unavailable")
        || lower.contains("connection")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind")]
#[expect(
    clippy::large_enum_variant,
    reason = "ResponseData is the tagged IPC contract; large variants are preserved inline to keep serde JSON compatibility obvious"
)]
pub enum ResponseData {
    DraftPreview {
        requires_save: bool,
        draft: Draft,
        from: mxr_core::Address,
        workspace: ArchiveWorkspaceData,
        send_identity: mxr_core::SendIdentity,
        pending_attachments: Vec<mxr_core::DraftAttachment>,
        report: mxr_core::DraftSafetyReport,
    },
    RemoteReady {
        /// A draining host still admits status and original-operation recovery.
        #[serde(default)]
        accepting_mail: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shutdown_deadline_at: Option<i64>,
        /// Changes with every daemon boot; stale lifecycle notices must not cross it.
        #[serde(default)]
        boot_id: String,
        #[serde(default)]
        attachment_transfer_supported: bool,
        #[serde(default)]
        capabilities: Vec<mxr_core::RemoteCapability>,
        #[serde(default)]
        draft_attachment_upload_supported: bool,
        #[serde(default)]
        draft_revision_supported: bool,
        #[serde(default)]
        send_outcome_supported: bool,
        protocol_version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_protocol_version: Option<u32>,
        host_id: String,
        workspace: ArchiveWorkspaceData,
        client_id: String,
    },
    RemoteAuthority {
        response: crate::RemoteResponse,
    },
    EventChanges {
        cursor: String,
        boot_id: String,
        #[serde(default)]
        events: Vec<SequencedDaemonEvent>,
        #[serde(default)]
        reset_required: bool,
        #[serde(default)]
        has_more: bool,
    },
    Envelopes {
        envelopes: Vec<Envelope>,
    },
    Envelope {
        envelope: Envelope,
    },
    Body {
        body: MessageBody,
    },
    Invite {
        invite: CalendarInviteData,
    },
    Invites {
        invites: Vec<CalendarInviteData>,
    },
    CalendarEvents {
        events: Vec<CalendarEventData>,
    },
    CalendarIcs {
        ics: String,
        filename: String,
    },
    CalDavStatus {
        status: CalDavStatusData,
    },
    CalDavEvents {
        events: Vec<CalDavEventData>,
        connected: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    CalDavWrite {
        result: CalDavWriteData,
    },
    CalendarInviteBackfill {
        /// Calendar-invite rows rebuilt from body metadata that was already
        /// parsed but missing a `calendar_invites` row.
        backfilled: u64,
        /// Messages re-hydrated from the provider because they carried a
        /// calendar attachment but no parsed calendar metadata (e.g. Gmail
        /// invites whose `.ics` arrived only as an attachment). Defaults to 0
        /// for older daemons.
        #[serde(default)]
        rehydrated: u64,
    },
    InviteResponsePreview {
        preview: CalendarInviteResponsePreview,
    },
    InviteResponseSent {
        result: CalendarInviteResponseResult,
    },
    HtmlImageAssets {
        message_id: MessageId,
        assets: Vec<HtmlImageAsset>,
    },
    InlineImageChunk {
        chunk: InlineImageChunkData,
    },
    AttachmentFile {
        file: AttachmentFile,
    },
    DraftAttachment {
        metadata: DraftAttachment,
    },
    AttachmentTransferMetadata {
        metadata: AttachmentTransferMetadata,
    },
    AttachmentChunk {
        chunk: AttachmentChunk,
    },
    Bodies {
        bodies: Vec<MessageBody>,
        #[serde(default)]
        failures: Vec<BodyFailure>,
    },
    Thread {
        thread: Thread,
        messages: Vec<Envelope>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<ThreadSummaryData>,
    },
    Threads {
        threads: Vec<Thread>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope_message_ids: Option<Vec<MessageId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        has_more: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        degraded: Option<crate::SearchDegraded>,
    },
    Labels {
        labels: Vec<Label>,
    },
    SystemMailboxCounts {
        mailboxes: Vec<SystemMailboxCount>,
    },
    Label {
        label: Label,
    },
    Categories {
        categories: Vec<PersonalCategory>,
    },
    CategoryNamePreview {
        normalized_name: String,
        available: bool,
    },
    CategoryMessages {
        envelopes: Vec<Envelope>,
        total: u32,
        has_more: bool,
    },
    CategoryMembershipStates {
        states: Vec<CategoryMembershipState>,
    },
    CategoryMembershipPreview {
        preview: CategoryMembershipPreview,
    },
    CategoryMembershipApplied {
        mutation_id: String,
        added: u32,
        removed: u32,
    },
    CategoryDeletePreview {
        preview: CategoryDeletePreview,
    },
    CategoryDeleted {
        category_id: CategoryId,
        name: String,
    },
    CategoryMembershipUndone {
        restored: u32,
        skipped: u32,
    },

    SearchResults {
        results: Vec<SearchResultItem>,
        #[serde(default)]
        total: u32,
        #[serde(default)]
        has_more: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_offset: Option<u32>,
        explain: Option<SearchExplain>,
        /// The page size the daemon actually used, which may come from
        /// `[search] max_results`. Older daemons omit it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        /// Set when the lexical index was unavailable and SQLite answered a
        /// narrower question. Absent when the index answered.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        degraded: Option<crate::SearchDegraded>,
    },
    SyncStatus {
        sync: AccountSyncStatus,
    },
    /// Targets selected by `Request::PreviewSyncAll`.
    SyncPlan {
        targets: Vec<SyncTarget>,
    },
    /// Per-account result of `Request::SyncAll`.
    SyncBatch {
        results: Vec<SyncAccountResult>,
    },
    /// Returned by `Request::GetFreshness`.
    Freshness {
        freshness: FreshnessData,
    },
    Count {
        count: u32,
    },
    SearchAggregation {
        query: String,
        group_by: SearchAggregationGroupBy,
        total: u32,
        groups: Vec<SearchAggregationRow>,
    },
    Headers {
        headers: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_results: Option<HeaderAuthResults>,
    },
    ReplyContext {
        context: ReplyContext,
    },
    ForwardContext {
        context: ForwardContext,
    },
    Drafts {
        drafts: Vec<Draft>,
    },
    /// A single locally-stored draft, returned by `Request::GetDraft`.
    Draft {
        draft: Draft,
    },
    DraftSyncStatuses {
        statuses: Vec<DraftSyncInfo>,
    },
    DraftSyncStatus {
        status: DraftSyncInfo,
    },
    SnoozedMessages {
        snoozed: Vec<Snoozed>,
    },
    /// List of messages currently flagged for reply-later.
    ReplyQueue {
        messages: Vec<Envelope>,
    },
    Snippets {
        snippets: Vec<SnippetData>,
    },
    /// Returned by `Request::ListScheduledSends`.
    ScheduledSends {
        sends: Vec<ScheduledSendData>,
    },
    SnippetData {
        snippet: SnippetData,
    },
    Deliveries {
        deliveries: Vec<DeliveryData>,
    },
    Delivery {
        delivery: DeliveryData,
    },
    DeliveryScan {
        summary: DeliveryScanSummary,
    },
    /// Returned by `Request::RebuildRelationshipProfiles`.
    RelationshipRebuild {
        summary: RelationshipRebuildSummary,
    },
    Signatures {
        signatures: Vec<SignatureData>,
    },
    SignatureData {
        signature: SignatureData,
    },
    SignatureDefaults {
        defaults: Vec<SignatureDefaultData>,
    },
    ResolvedSignature {
        signature: Option<SignatureData>,
    },
    SenderProfile {
        profile: Option<SenderProfileData>,
    },
    Senders {
        senders: Vec<SenderSummaryData>,
    },
    /// Per-saved-search unread counts. Map shape so callers can do
    /// fast id-keyed lookups when rendering the tab strip; missing
    /// entries render as a bare label (no `(0)` clutter).
    SavedSearchUnreadCounts {
        counts: std::collections::HashMap<SavedSearchId, u32>,
    },
    RelationshipProfile {
        profile: Option<RelationshipProfileData>,
    },
    CommitmentList {
        commitments: Vec<CommitmentData>,
    },
    UserVoice {
        profile: Option<UserVoiceProfileData>,
    },
    HumanizerReport {
        report: HumanizerReportSummaryData,
    },
    HumanizedText {
        text: String,
        report: HumanizerReportSummaryData,
        iterations: u8,
        /// The model that rewrote the text, when one did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rewrite: Option<DraftRewriteProvenanceData>,
    },
    ScreenerQueue {
        entries: Vec<ScreenerQueueEntryData>,
    },
    ScreenerDecisions {
        decisions: Vec<ScreenerDecisionData>,
    },
    ThreadSummary {
        text: String,
        model: String,
    },
    TriageResults {
        messages: Vec<TriageMessageData>,
        total: u32,
        has_more: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_offset: Option<u32>,
        llm_calls: u32,
        prompt_version: String,
    },
    DraftSuggestion {
        body: String,
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice_match: Option<VoiceMatchData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        humanizer: Option<HumanizerReportSummaryData>,
        #[serde(default)]
        rewrite_iterations: u8,
        /// Tone/length the daemon inferred from the relationship (the
        /// effective values used, even when the caller overrode them) so
        /// the UI can show "Matched to {sender}" without re-deriving.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inferred_register: Option<VoiceRegisterData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inferred_length: Option<DraftLengthHintData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context_note: Option<String>,
        /// What the draft was written from, for the "which model, whose
        /// history, which emails" line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provenance: Option<DraftProvenanceData>,
    },
    DraftEval {
        cases: Vec<DraftEvalCaseData>,
        summary: DraftEvalSummaryData,
    },
    /// Returned by `Request::ComposeAssist`.
    ComposeProposal {
        proposal: ComposeProposalData,
    },
    /// Returned by `Request::ApplyComposeProposal`: the stored draft now holds
    /// the proposal; `text_hash` is the hex SHA-256 of its new text region.
    ComposeApplied {
        draft_id: DraftId,
        text_hash: String,
    },
    /// Returned by `Request::DraftEvalQuick`: the labelled synthetic corpus
    /// only, never the user's mail.
    DraftEvalQuick {
        cases: Vec<DraftEvalQuickCaseData>,
        summary: DraftEvalQuickSummaryData,
    },
    /// Returned by `Request::ClassifyEval`. Mismatches are sorted by
    /// scenario, then provider id, then question.
    ClassifyReport {
        report: ClassifyReportData,
    },
    ClassifyCompare {
        comparison: ClassifyComparisonData,
    },
    ClassifyEval {
        summary: ClassifyEvalSummaryData,
        mismatches: Vec<ClassifyEvalMismatchData>,
    },
    ExportResult {
        content: String,
    },
    MutationResult {
        result: MutationResultData,
    },
    ArchiveWorkspace {
        workspace: ArchiveWorkspaceData,
    },
    RecoveryStatus {
        recovery: mxr_core::RecoveryStatusData,
    },
    RecoveryAction {
        action: mxr_core::RecoveryActionData,
    },
    ArchiveOperation {
        operation: ArchiveOperationData,
    },
    JobStarted {
        job: JobData,
    },
    Jobs {
        jobs: Vec<JobData>,
    },
    Job {
        job: JobData,
    },
    UndoPreview {
        preview: UndoPreview,
    },
    SelectionPreview {
        preview: SelectionPreviewData,
    },
    UnsubscribePurgeResult {
        result: UnsubscribePurgeResultData,
    },
    /// Returned by `Request::Unsubscribe` to a remote caller whose message
    /// unsubscribes through a web page: the caller opens `url` on its own
    /// device. Host-local callers get `Ack` after the host opens the page.
    UnsubscribePage {
        url: String,
    },
    UnsubscribePlan {
        plan: UnsubscribePlanData,
    },

    RuleCategoriesResult {
        preview: RuleCategoriesPreviewData,
    },
    CategoryMembershipExplanation {
        explanation: serde_json::Value,
    },
    RuleTreatmentResult {
        preview: RuleTreatmentPreviewData,
    },
    Rules {
        rules: Vec<serde_json::Value>,
    },
    RuleData {
        rule: serde_json::Value,
    },
    Accounts {
        accounts: Vec<AccountSummaryData>,
    },
    AccountsConfig {
        accounts: Vec<AccountConfigData>,
    },
    AccountOperation {
        result: AccountOperationResult,
    },
    AccountDiscovery {
        discovery: AccountDiscoveryData,
    },
    CompanionApps {
        computer: String,
        apps: Vec<CompanionAppData>,
    },
    AuthSession {
        session: AuthSessionData,
    },
    RuleFormData {
        form: RuleFormData,
    },
    RuleDryRun {
        results: Vec<serde_json::Value>,
    },
    SavedSearches {
        searches: Vec<mxr_core::types::SavedSearch>,
    },
    Subscriptions {
        subscriptions: Vec<mxr_core::types::SubscriptionSummary>,
    },
    StorageBreakdown {
        rows: Vec<StorageBucket>,
    },
    LargestMessages {
        rows: Vec<LargestMessageRow>,
    },
    Wrapped {
        summary: WrappedSummary,
    },
    StaleThreads {
        rows: Vec<StaleThreadRow>,
    },
    ContactAsymmetry {
        rows: Vec<ContactAsymmetryRow>,
    },
    ContactDecay {
        rows: Vec<ContactDecayRow>,
    },
    RefreshedContacts {
        rows: u32,
    },
    StoreCompaction {
        report: StoreCompactionReport,
    },
    AnalyticsRebuildSummary {
        directions_reclassified: u32,
        list_ids_backfilled: u32,
        reply_pairs_resolved: u32,
        business_hours_backfilled: u32,
        contacts_rows: u32,
    },
    ResponseTime {
        summary: ResponseTimeSummary,
    },
    AccountAddresses {
        addresses: Vec<mxr_core::types::AccountAddress>,
    },
    /// Reply to an address add, remove or primary change: how many stored
    /// messages of the account were reclassified to match the new owned set.
    AccountAddressChanged {
        /// Inbound messages now read as outbound: their sender is owned.
        to_outbound: u32,
        /// Outbound messages now read as inbound: their sender is no longer owned.
        to_inbound: u32,
    },
    /// Effective From address resolved (and ownership-validated) by
    /// `Request::ResolveSendFrom`.
    ResolvedSendFrom {
        from: mxr_core::types::Address,
    },
    SemanticStatus {
        snapshot: SemanticStatusSnapshot,
    },
    LlmStatus {
        snapshot: LlmStatusSnapshot,
    },
    LlmConfig {
        config: LlmConfigData,
    },
    LlmKeyChange {
        change: LlmKeyChangeData,
    },
    NotificationChimes {
        config: NotificationChimesData,
    },
    NotificationChimePreview {
        event: NotificationChimeEventData,
        sound: NotificationChimeSoundData,
        played: bool,
    },
    SavedSearchData {
        search: mxr_core::types::SavedSearch,
    },

    EventLogEntries {
        entries: Vec<EventLogEntry>,
    },
    LogLines {
        lines: Vec<String>,
    },
    DoctorReport {
        report: DoctorReport,
    },
    BugReport {
        content: String,
    },
    RuleHistory {
        entries: Vec<serde_json::Value>,
    },
    Status {
        #[serde(default)]
        workspace_owner_supported: bool,
        #[serde(default)]
        draft_revision_supported: bool,
        #[serde(default)]
        send_outcome_supported: bool,
        #[serde(default)]
        archive_recovery_supported: bool,
        #[serde(default)]
        recovery_supported: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovery: Option<mxr_core::RecoveryStatusData>,
        #[serde(default)]
        attachment_transfer_supported: bool,
        #[serde(default)]
        draft_attachment_upload_supported: bool,
        uptime_secs: u64,
        accounts: Vec<String>,
        total_messages: u32,
        #[serde(default)]
        daemon_pid: Option<u32>,
        #[serde(default)]
        sync_statuses: Vec<AccountSyncStatus>,
        #[serde(default)]
        protocol_version: u32,
        #[serde(default)]
        daemon_version: Option<String>,
        #[serde(default)]
        daemon_build_id: Option<String>,
        #[serde(default)]
        repair_required: bool,
        #[serde(default)]
        semantic_runtime: Option<SemanticRuntimeMetrics>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feature_health: Option<FeatureHealthReport>,
        /// The DB-backed part of this snapshot (`accounts`, `total_messages`,
        /// `sync_statuses`) timed out and carries no reading: those three
        /// fields are empty/zero because the daemon could not answer in time,
        /// not because the store is empty or idle. Poll again rather than
        /// concluding anything from them. The DB-free fields (versions,
        /// `daemon_pid`, `feature_health`) are always a real reading.
        #[serde(default)]
        degraded: bool,
    },
    Pong,
    DaemonIdentity {
        protocol_version: u32,
        daemon_version: String,
        daemon_build_id: String,
        daemon_pid: u32,
    },
    Ack,
    /// Success reply to [`Request::Authenticate`]: the connection is now
    /// trusted for the remainder of its lifetime (phase 5 token transports).
    Authenticated,
    /// Returned by `Request::SendDraft` and `Request::SendStoredDraft` on
    /// success. Carries the IDs minted during synthetic Sent ingestion so
    /// callers can navigate to or reference the just-sent message without
    /// waiting for the next sync.
    SendReceipt {
        local_message_id: MessageId,
        provider_message_id: Option<String>,
        rfc2822_message_id: String,
    },
    /// Durable result of `Request::GetSendOutcome`.
    SendOutcome {
        outcome: Option<mxr_core::DraftSendOutcome>,
    },
    SendRecoveryPreview {
        outcome: mxr_core::DraftSendOutcome,
        recoverable: bool,
        reason: String,
        evidence_sha256: Option<String>,
    },
    /// Returned by `Request::ExtractDraftCommitments`.
    DraftCommitments {
        candidates: Vec<DraftCommitmentCandidateData>,
    },
    /// Returned by `Request::ListOwedReplies`.
    OwedReplies {
        rows: Vec<OwedReplyRowData>,
        /// The desk's people split for the account (default mode only):
        /// `write_with` is the people these rows are with, `others` the
        /// people who wrote to you and wait in Messages.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        people: Option<PeopleSplitData>,
    },
    /// Returned by `Request::ArchiveAsk`.
    ArchiveAnswer {
        answer: ArchiveAnswerData,
    },
    /// Returned by `Request::ListDecisionLog`.
    DecisionLog {
        decisions: Vec<DecisionLogEntryData>,
    },
    /// Returned by `Request::GetDecision`. `None` when the id is
    /// unknown — CLI surfaces that as "not found", not as an error.
    DecisionDetail {
        decision: Option<DecisionLogEntryData>,
    },
    /// Returned by `Request::RebuildDecisionLog`.
    DecisionLogRebuildSummary {
        extracted: u32,
        skipped: u32,
        errors: u32,
    },
    /// Returned by `Request::SendTimeRecommendation`.
    SendTimeRecommendationResponse {
        recommendation: SendTimeRecommendationData,
    },
    /// Returned by `Request::ListCadenceWatch`.
    CadenceWatchList {
        entries: Vec<RelationshipWatchEntryData>,
    },
    /// Returned by `Request::ListCadenceDrift`.
    CadenceDriftList {
        rows: Vec<CadenceDriftRowData>,
    },
    /// Returned by `Request::GetThreadBriefing` or
    /// `Request::GetRecipientBriefing`.
    ThreadBriefing {
        briefing: ThreadBriefingData,
    },
    RecipientBriefing {
        briefing: ThreadBriefingData,
    },
    /// Returned by `Request::SuggestCollaborators`.
    SuggestedCollaborators {
        suggestions: Vec<SuggestedRecipientData>,
    },
    /// Returned by `Request::FindExpert`.
    ExpertSuggestions {
        experts: Vec<ExpertSuggestionData>,
    },
    /// Returned by `Request::ExplainEntity`.
    EntityExplanation {
        entity: EntityExplanationData,
    },
    /// Returned by `Request::CheckDraftSafety` and surfaced to CLI / TUI.
    DraftSafetyReportResponse {
        report: DraftSafetyReport,
    },

    /// Paginated activity rows. See `Request::ListActivity`.
    ActivityEntries {
        entries: Vec<ActivityEntry>,
        next_cursor: Option<ActivityCursor>,
    },
    /// Returned by `Request::CountActivity`. (Distinct from the
    /// `Count { count: u32 }` variant returned by the mail `Count`
    /// request — different scale, different consumer.)
    ActivityCount {
        count: i64,
    },
    /// Returned by `Request::ActivityStats`. Buckets are pre-sorted.
    ActivityStatBuckets {
        buckets: Vec<ActivityStatBucket>,
    },
    /// Returned by `Request::ExportActivity`. Either `body` or `path` is set
    /// depending on whether the export was inline or written to disk.
    ActivityExportResult {
        format: ActivityExportFormat,
        count: i64,
        size_bytes: u64,
        body: Option<String>,
        path: Option<String>,
    },
    /// Returned by mutating activity verbs. `count` is the row count
    /// affected (or that *would* be affected when `dry_run=true`).
    ActivityAffected {
        count: i64,
        dry_run: bool,
    },
    /// Generic acknowledgement for verbs that have no return payload
    /// (`PauseActivity`, `ResumeActivity`).
    Acknowledged,

    SavedActivityFilters {
        entries: Vec<SavedActivityFilterEntry>,
    },
    SavedActivityFilterDetail {
        entry: Option<SavedActivityFilterEntry>,
    },
    /// Distinct event-log categories, recency-ordered.
    EventCategories {
        categories: Vec<String>,
    },
    /// Count for an event-log filter.
    EventLogCount {
        count: i64,
    },

    /// Returned by `Request::ResolveTime`. Exactly one of `resolution` and
    /// `error` is set; a phrase that doesn't resolve is a normal answer,
    /// not an IPC failure, so live previews can show why.
    ResolvedTime {
        input: String,
        resolution: Option<mxr_core::natural_time::TimeResolution>,
        error: Option<mxr_core::natural_time::TimeResolveError>,
    },

    /// Returned by `Request::GetThreadContext`.
    ThreadContext {
        context: ThreadContextData,
    },
    /// Returned by `Request::GetThreadGist`.
    ThreadGist {
        gist: ThreadGistData,
    },
    /// Returned by `Request::GetDesk`.
    Desk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        owed: DeskLaneData,
        due: DeskLaneData,
        waiting: DeskLaneData,
        people_new: DeskLaneData,
        /// People waiting on you, split as every surface counts them.
        #[serde(default)]
        people: PeopleSplitData,
        elsewhere: DeskElsewhereData,
        /// The latest message from a person that reached the inbox, for
        /// "nothing from people since ..." lines.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_from_people_at: Option<chrono::DateTime<chrono::Utc>>,
        generated_at: chrono::DateTime<chrono::Utc>,
    },
    /// Returned by `Request::DismissDeskThreads`: the threads that were (or,
    /// with `dry_run`, would be) taken off Waiting.
    DeskThreadsDismissed {
        threads: Vec<DeskThreadRefData>,
        dry_run: bool,
    },
    /// Returned by `Request::RestoreDeskThreads`.
    DeskThreadsRestored {
        restored: u64,
    },
    /// Returned by `Request::DetectPromises`.
    Promises {
        detection: PromiseDetectionData,
    },
    /// Returned by `Request::RecordPromise`. With `dry_run` the commitment
    /// is what would be stored and its `id` is empty.
    RecordedPromise {
        commitment: CommitmentData,
        dry_run: bool,
    },
    MicrosoftTodoStatus {
        status: MicrosoftTodoStatusData,
    },
    MicrosoftTodoSend {
        result: MicrosoftTodoSendData,
    },
    MicrosoftTodoSync {
        sync: MicrosoftTodoSyncData,
    },
    /// Returned by `Request::GetTodoRunway`.
    TodoRunway {
        runway: TodoRunwayData,
    },
    /// Returned by `Request::ListTodos`.
    Todos {
        todos: Vec<TodoData>,
    },
    /// Returned by `Request::GetTodo`.
    Todo {
        todo: TodoData,
    },
    /// Returned by `Request::GetTodoPaymentDetails`.
    TodoPaymentDetails {
        details: TodoPaymentDetailsData,
    },
    /// Returned by every to-do mutation.
    TodoChange {
        change: TodoChangeData,
    },
    /// Returned by `Request::GetTodoCatchup`.
    TodoCatchup {
        catchup: TodoCatchupData,
    },
    /// Returned by `Request::GetKeymap`.
    Keymap {
        keymap: KeymapData,
    },
    /// Returned by `Request::UpdateKeys`.
    KeysUpdate {
        update: KeysUpdateData,
    },
    /// Returned by `Request::GetModeGuide` and `Request::SetHintSeen`.
    ModeGuides {
        guides: Vec<ModeGuideData>,
    },
    /// Returned by `Request::SetHintSeen` for a "Next time" hint: whether
    /// this request is the one that marked it seen, so a client names the
    /// key exactly once per profile, whichever client runs the action first.
    HintSeen {
        hint: String,
        newly_seen: bool,
    },
    /// Returned by `Request::GetNow`.
    Now {
        now: NowData,
    },
    /// Returned by `Request::ListOneTimeCodes`.
    OneTimeCodes {
        codes: Vec<OneTimeCodeData>,
    },
    /// Returned by `Request::GetUpdatesDigest`.
    UpdatesDigest {
        digest: UpdatesDigestData,
    },
    /// Returned by `Request::LetGoDigest`.
    UpdatesLetGo {
        result: UpdatesLetGoData,
    },
    /// Returned by `Request::SetUpdateSource`.
    UpdateSource {
        change: UpdateSourceChangeData,
    },
    /// Returned by `Request::GetArrivals`.
    Arrivals {
        arrivals: ArrivalsData,
    },
    /// Returned by `Request::ListArrivals`.
    ArrivalList {
        list: ArrivalListData,
    },
    /// Returned by `Request::GetArrivalModes`, one per email the ledger
    /// has, in request order.
    ArrivalModes {
        items: Vec<ArrivalItemData>,
    },
    /// Returned by `Request::MoveMessage`.
    MessageMoved {
        outcome: MoveOutcomeData,
    },
    /// Returned by `Request::UndoMove`.
    MoveUndone {
        correction_id: i64,
        /// "Moved back to Newsletters." or "Already undone."
        copy: String,
    },
    /// Returned by `Request::ListCorrections`.
    Corrections {
        corrections: Vec<CorrectionData>,
    },
    /// Returned by `Request::GetRail`.
    Rail {
        rail: RailData,
    },
    /// Returned by `Request::GetModeMembership`, one entry per thread
    /// found, in request order.
    ModeMembership {
        threads: Vec<ThreadModesData>,
    },
    /// Returned by `Request::GetThreadPreviews`, one entry per thread found.
    ThreadPreviews {
        previews: Vec<ThreadPreviewData>,
    },
    /// Returned by `Request::SetModeDone`, one outcome per thread in
    /// request order. `mutation_id` undoes the whole run.
    /// Returned by `Request::ListRecords`.
    RecordLedger {
        ledger: RecordLedgerData,
    },
    /// Returned by `Request::ListRecordSubscriptions`.
    RecordSubscriptions {
        subscriptions: RecordSubscriptionsData,
    },
    /// Returned by `Request::GetRecord`.
    Record {
        record: RecordData,
    },
    /// Returned by `Request::AnswerFromRecords`.
    RecordAnswer {
        answer: RecordAnswerData,
    },
    /// Returned by the record mutations.
    RecordChange {
        change: RecordChangeData,
    },
    /// Returned by `Request::ExportRecords`.
    RecordExport {
        export: RecordExportData,
    },
    ModeDone {
        items: Vec<ModeDoneOutcomeData>,
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mutation_id: Option<String>,
        /// Something changed but its undo could not be saved.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo_unavailable: bool,
    },
    /// Returned by `Request::ListMessages`.
    Messages {
        messages: MessagesData,
    },
    /// Returned by `Request::GetPerson`.
    PersonPage {
        page: PersonPageData,
    },
    /// Returned by `Request::AckMessage`.
    MessagesAck {
        ack: AckPlanData,
    },
    /// Returned by `Request::MergePeople` and `Request::SplitPerson`.
    PersonMerge {
        merge: PersonMergeData,
    },
    /// Returned by `Request::ListMergeSuggestions`.
    MergeSuggestions {
        suggestions: Vec<MergeSuggestionData>,
    },
    /// Returned by `Request::GetReadingEdition`.
    ReadingEdition {
        edition: ReadingEditionData,
    },
    /// Returned by `Request::GetReadingItem`.
    ReadingItem {
        item: ReadingItemDetailData,
    },
    /// Returned by `Request::SetReadingLater`.
    ReadingLater {
        items: Vec<ReadingLaterOutcomeData>,
        dry_run: bool,
        /// Items on Later after this (unchanged on a dry run).
        later_count: u32,
        /// "Saved to Later. 4 things saved."
        copy: String,
    },
    /// Returned by `Request::RecordReadingEngagement`.
    ReadingEngagement {
        item_key: String,
        /// False when `MXR_ACTIVITY=off` or activity is paused.
        recorded: bool,
        finished: bool,
    },
    /// Returned by `Request::FetchArticle`.
    ReadingArticle {
        fetch: ReadingFetchData,
    },
    /// Returned by `Request::SaveHighlight`.
    ReadingHighlight {
        highlight: ReadingHighlightData,
    },
    /// Returned by `Request::UpdateHighlight` and `Request::RemoveHighlight`.
    ReadingHighlightChanged {
        change: ReadingHighlightChangeData,
    },
    /// Returned by `Request::GetMarginaliaStatus` and
    /// `Request::SetMarginaliaConnection`.
    MarginaliaStatus {
        status: MarginaliaStatusData,
    },
    /// Returned by `Request::SendReadingToMarginalia`.
    MarginaliaSend {
        send: MarginaliaSendData,
    },
    /// Returned by `Request::SyncMarginaliaHighlights`.
    MarginaliaSync {
        sync: MarginaliaSyncData,
    },
    /// Returned by `Request::GetAssistantAvailability`.
    AssistantAvailability {
        availability: AssistantAvailabilityData,
    },
    /// Returned by `Request::GetAssistantModels`.
    AssistantModels {
        models: AssistantModelsData,
    },
    /// Returned by `Request::GetComposeModels`.
    ComposeModels {
        models: AssistantModelsData,
    },
    /// Returned by `Request::SetAssistantModel`.
    AssistantModelChange {
        change: AssistantModelChangeData,
    },
    /// Returned by the assistant's send, decide, cancel and get requests.
    AssistantConversation {
        conversation: AssistantConversationData,
    },
    /// Returned by `Request::ListAssistantConversations`.
    AssistantConversations {
        conversations: Vec<AssistantConversationSummaryData>,
    },
    /// Returned by `Request::GetAssistantStepRows`. `listed` counts the rows
    /// returned; `total` is the readout's total, which can be larger when
    /// the tool returned only one page.
    AssistantStepRows {
        rows: Vec<AssistantReadoutRowData>,
        listed: u64,
        total: Option<u64>,
    },
    /// Returned by `Request::DeleteAssistantConversation`.
    AssistantDelete {
        delete: AssistantDeleteData,
    },
    /// Returned by `Request::ExportReadingHighlights`.
    ReadingHighlights {
        highlights: Vec<ReadingHighlightData>,
        markdown: String,
    },
    /// Returned by `Request::SetReadingSource`.
    ReadingSource {
        source: ReadingSourceData,
    },
    /// Returned by `Request::ListPlace`.
    Place {
        place: MailPlaceData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
        bundles: Vec<PlaceBundleData>,
        /// Bundles in the whole place, not just this page.
        total_bundles: u32,
        /// Messages in the whole place.
        total_messages: u32,
        generated_at: chrono::DateTime<chrono::Utc>,
    },
    /// Returned by `Request::GetMessageKind`.
    MessageKind {
        /// The exact stored home decision; absent for outbound context mail.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        assessment: Option<mxr_core::assessment::MailAssessment>,
        account_id: AccountId,
        message_id: MessageId,
        sender_email: String,
        mail_kind: MailKindData,
    },
    /// Returned by `Request::SetSenderKind`. `previous` is the kind the user
    /// had chosen before (`None`: automatic), for undo.
    SenderKindSet {
        account_id: AccountId,
        sender_email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_kind: Option<SenderKindData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous: Option<SenderKindData>,
    },
    /// Returned by `Request::PinMessages`: how many messages changed.
    MessagesPinned {
        changed: u32,
        pinned: bool,
    },
    /// Returned by `Request::SweepPlace`. `job` is the archive job, absent
    /// for a dry run or when nothing matched.
    PlaceSwept {
        preview: SweepPreviewData,
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job: Option<JobData>,
    },
    /// Returned by `Request::ResolveDeskItems`, one outcome per item in
    /// request order. `mutation_id` undoes the whole run.
    DeskItemsResolved {
        items: Vec<DeskDoneOutcomeData>,
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mutation_id: Option<String>,
        /// Something changed but its undo could not be saved.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo_unavailable: bool,
    },
    /// Returned by `Request::GetThreadGists`.
    ThreadGists {
        batch: ThreadGistBatchData,
    },
    /// Returned by `Request::DeferThreads`, one item per conversation in
    /// request order. `mutation_id` undoes the whole run.
    ThreadsDeferred {
        items: Vec<DeferredThreadData>,
        until: chrono::DateTime<chrono::Utc>,
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mutation_id: Option<String>,
        /// Something changed but its undo could not be saved.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo_unavailable: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CategoryMembershipPreview {
    #[serde(default)]
    pub effects: Vec<CategoryAssignmentEffect>,
    pub category_ids: Vec<CategoryId>,
    pub message_count: u32,
    pub added: u32,
    pub removed: u32,
    pub preview_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CategoryDeletePreview {
    pub category_id: CategoryId,
    pub name: String,
    pub affected_messages: u32,
    pub preview_token: String,
}

impl ResponseData {
    /// The `ResolveTime` answer for `input`: a failed parse is data, not an
    /// IPC error, so previews can show why.
    pub fn resolved_time(
        input: &str,
        result: Result<
            mxr_core::natural_time::TimeResolution,
            mxr_core::natural_time::TimeResolveError,
        >,
    ) -> Self {
        let (resolution, error) = match result {
            Ok(resolution) => (Some(resolution), None),
            Err(error) => (None, Some(error)),
        };
        Self::ResolvedTime {
            input: input.to_string(),
            resolution,
            error,
        }
    }

    pub const fn category(&self) -> IpcCategory {
        match self {
            Self::Envelopes { .. }
            | Self::Envelope { .. }
            | Self::Body { .. }
            | Self::Invite { .. }
            | Self::Invites { .. }
            | Self::CalendarEvents { .. }
            | Self::CalendarIcs { .. }
            | Self::CalDavStatus { .. }
            | Self::CalDavEvents { .. }
            | Self::CalDavWrite { .. }
            | Self::CalendarInviteBackfill { .. }
            | Self::InviteResponsePreview { .. }
            | Self::InviteResponseSent { .. }
            | Self::HtmlImageAssets { .. }
            | Self::InlineImageChunk { .. }
            | Self::AttachmentFile { .. }
            | Self::AttachmentTransferMetadata { .. }
            | Self::AttachmentChunk { .. }
            | Self::DraftAttachment { .. }
            | Self::Bodies { .. }
            | Self::Thread { .. }
            | Self::Threads { .. }
            | Self::Labels { .. }
            | Self::SystemMailboxCounts { .. }
            | Self::Label { .. }
            | Self::Categories { .. }
            | Self::CategoryNamePreview { .. }
            | Self::CategoryMessages { .. }
            | Self::CategoryMembershipStates { .. }
            | Self::CategoryMembershipPreview { .. }
            | Self::CategoryMembershipApplied { .. }
            | Self::CategoryDeletePreview { .. }
            | Self::CategoryDeleted { .. }
            | Self::CategoryMembershipUndone { .. }
            | Self::SearchResults { .. }
            | Self::SyncStatus { .. }
            | Self::SyncPlan { .. }
            | Self::SyncBatch { .. }
            | Self::Freshness { .. }
            | Self::Count { .. }
            | Self::SearchAggregation { .. }
            | Self::Headers { .. }
            | Self::ReplyContext { .. }
            | Self::ForwardContext { .. }
            | Self::Drafts { .. }
            | Self::Draft { .. }
            | Self::DraftSyncStatuses { .. }
            | Self::DraftSyncStatus { .. }
            | Self::SnoozedMessages { .. }
            | Self::ReplyQueue { .. }
            | Self::Snippets { .. }
            | Self::ScheduledSends { .. }
            | Self::SnippetData { .. }
            | Self::Deliveries { .. }
            | Self::Delivery { .. }
            | Self::DeliveryScan { .. }
            | Self::RelationshipRebuild { .. }
            | Self::Signatures { .. }
            | Self::SignatureData { .. }
            | Self::SignatureDefaults { .. }
            | Self::ResolvedSignature { .. }
            | Self::SenderProfile { .. }
            | Self::Senders { .. }
            | Self::SavedSearchUnreadCounts { .. }
            | Self::RelationshipProfile { .. }
            | Self::CommitmentList { .. }
            | Self::UserVoice { .. }
            | Self::HumanizerReport { .. }
            | Self::HumanizedText { .. }
            | Self::ScreenerQueue { .. }
            | Self::ScreenerDecisions { .. }
            | Self::ThreadSummary { .. }
            | Self::TriageResults { .. }
            | Self::DraftSuggestion { .. }
            | Self::ComposeProposal { .. }
            | Self::ComposeApplied { .. }
            | Self::DraftEval { .. }
            | Self::DraftEvalQuick { .. }
            | Self::ClassifyReport { .. }
            | Self::ClassifyCompare { .. }
            | Self::ClassifyEval { .. }
            | Self::ExportResult { .. }
            | Self::MutationResult { .. }
            | Self::ArchiveWorkspace { .. }
            | Self::RecoveryStatus { .. }
            | Self::RecoveryAction { .. }
            | Self::ArchiveOperation { .. }
            | Self::JobStarted { .. }
            | Self::Jobs { .. }
            | Self::Job { .. }
            | Self::UndoPreview { .. }
            | Self::SelectionPreview { .. }
            | Self::UnsubscribePurgeResult { .. }
            | Self::UnsubscribePage { .. }
            | Self::UnsubscribePlan { .. }
            | Self::SendOutcome { .. }
            | Self::SendRecoveryPreview { .. }
            | Self::SendReceipt { .. }
            | Self::ResolvedSendFrom { .. }
            | Self::DraftSafetyReportResponse { .. }
            | Self::DraftCommitments { .. }
            | Self::OwedReplies { .. }
            | Self::Desk { .. }
            | Self::DeskThreadsDismissed { .. }
            | Self::DeskThreadsRestored { .. }
            | Self::DeskItemsResolved { .. }
            | Self::Place { .. }
            | Self::MessageKind { .. }
            | Self::SenderKindSet { .. }
            | Self::MessagesPinned { .. }
            | Self::PlaceSwept { .. }
            | Self::ArchiveAnswer { .. }
            | Self::DecisionLog { .. }
            | Self::DecisionDetail { .. }
            | Self::SendTimeRecommendationResponse { .. }
            | Self::DecisionLogRebuildSummary { .. }
            | Self::CadenceWatchList { .. }
            | Self::CadenceDriftList { .. }
            | Self::ThreadBriefing { .. }
            | Self::ThreadContext { .. }
            | Self::ThreadGist { .. }
            | Self::ThreadGists { .. }
            | Self::ThreadsDeferred { .. }
            | Self::Promises { .. }
            | Self::RecordedPromise { .. }
            | Self::TodoRunway { .. }
            | Self::MicrosoftTodoStatus { .. }
            | Self::MicrosoftTodoSend { .. }
            | Self::MicrosoftTodoSync { .. }
            | Self::Todos { .. }
            | Self::Todo { .. }
            | Self::TodoPaymentDetails { .. }
            | Self::TodoChange { .. }
            | Self::TodoCatchup { .. }
            | Self::ModeGuides { .. }
            | Self::HintSeen { .. }
            | Self::Now { .. }
            | Self::Arrivals { .. }
            | Self::ArrivalList { .. }
            | Self::ArrivalModes { .. }
            | Self::MessageMoved { .. }
            | Self::MoveUndone { .. }
            | Self::Corrections { .. }
            | Self::Rail { .. }
            | Self::ModeMembership { .. }
            | Self::ThreadPreviews { .. }
            | Self::ModeDone { .. }
            | Self::Messages { .. }
            | Self::PersonPage { .. }
            | Self::MessagesAck { .. }
            | Self::PersonMerge { .. }
            | Self::MergeSuggestions { .. }
            | Self::RecordLedger { .. }
            | Self::Record { .. }
            | Self::RecordAnswer { .. }
            | Self::RecordChange { .. }
            | Self::RecordExport { .. }
            | Self::ReadingEdition { .. }
            | Self::ReadingItem { .. }
            | Self::ReadingLater { .. }
            | Self::ReadingEngagement { .. }
            | Self::ReadingArticle { .. }
            | Self::ReadingHighlight { .. }
            | Self::ReadingHighlightChanged { .. }
            | Self::ReadingHighlights { .. }
            | Self::ReadingSource { .. }
            | Self::MarginaliaStatus { .. }
            | Self::MarginaliaSend { .. }
            | Self::MarginaliaSync { .. }
            | Self::AssistantAvailability { .. }
            | Self::AssistantModels { .. }
            | Self::ComposeModels { .. }
            | Self::AssistantModelChange { .. }
            | Self::AssistantConversation { .. }
            | Self::AssistantConversations { .. }
            | Self::AssistantStepRows { .. }
            | Self::AssistantDelete { .. }
            | Self::OneTimeCodes { .. }
            | Self::UpdatesDigest { .. }
            | Self::UpdatesLetGo { .. }
            | Self::UpdateSource { .. }
            | Self::RecordSubscriptions { .. }
            | Self::RecipientBriefing { .. }
            | Self::SuggestedCollaborators { .. }
            | Self::ExpertSuggestions { .. }
            | Self::EntityExplanation { .. } => IpcCategory::CoreMail,
            Self::RuleCategoriesResult { .. }
            | Self::CategoryMembershipExplanation { .. }
            | Self::RuleTreatmentResult { .. }
            | Self::Rules { .. }
            | Self::RuleData { .. }
            | Self::Accounts { .. }
            | Self::AccountsConfig { .. }
            | Self::AccountOperation { .. }
            | Self::AccountDiscovery { .. }
            | Self::CompanionApps { .. }
            | Self::AuthSession { .. }
            | Self::RuleFormData { .. }
            | Self::RuleDryRun { .. }
            | Self::SavedSearches { .. }
            | Self::Subscriptions { .. }
            | Self::StorageBreakdown { .. }
            | Self::LargestMessages { .. }
            | Self::Wrapped { .. }
            | Self::StaleThreads { .. }
            | Self::ContactAsymmetry { .. }
            | Self::ContactDecay { .. }
            | Self::RefreshedContacts { .. }
            | Self::StoreCompaction { .. }
            | Self::AnalyticsRebuildSummary { .. }
            | Self::ResponseTime { .. }
            | Self::AccountAddresses { .. }
            | Self::AccountAddressChanged { .. }
            | Self::LlmStatus { .. }
            | Self::LlmConfig { .. }
            | Self::LlmKeyChange { .. }
            | Self::NotificationChimes { .. }
            | Self::NotificationChimePreview { .. }
            | Self::SemanticStatus { .. }
            | Self::SavedSearchData { .. }
            | Self::ResolvedTime { .. }
            | Self::Keymap { .. }
            | Self::KeysUpdate { .. } => IpcCategory::MxrPlatform,
            Self::DraftPreview { .. }
            | Self::RemoteReady { .. }
            | Self::RemoteAuthority { .. }
            | Self::EventLogEntries { .. }
            | Self::LogLines { .. }
            | Self::DoctorReport { .. }
            | Self::BugReport { .. }
            | Self::RuleHistory { .. }
            | Self::Status { .. }
            | Self::Pong
            | Self::DaemonIdentity { .. }
            | Self::EventChanges { .. }
            | Self::Ack
            | Self::Authenticated
            | Self::ActivityEntries { .. }
            | Self::ActivityCount { .. }
            | Self::ActivityStatBuckets { .. }
            | Self::ActivityExportResult { .. }
            | Self::ActivityAffected { .. }
            | Self::Acknowledged
            | Self::SavedActivityFilters { .. }
            | Self::SavedActivityFilterDetail { .. }
            | Self::EventCategories { .. }
            | Self::EventLogCount { .. } => IpcCategory::AdminMaintenance,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchResultItem {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub score: f32,
    pub mode: SearchMode,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SearchAggregationGroupBy {
    From,
    List,
    Category,
}

impl SearchAggregationGroupBy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::From => "from",
            Self::List => "list",
            Self::Category => "category",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchAggregationRow {
    pub key: String,
    pub label: String,
    pub count: u32,
    pub unread: u32,
    /// Oldest message timestamp in this group (Unix seconds).
    pub oldest: Option<i64>,
    /// Newest message timestamp in this group (Unix seconds).
    pub newest: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BodyFailure {
    pub message_id: MessageId,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalendarInviteData {
    pub id: CalendarInviteId,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub metadata: CalendarMetadata,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalendarEventData {
    pub id: String,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub source_kind: String,
    pub event_kind: String,
    pub stage: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at_utc: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at_utc: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tzid: Option<String>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location_or_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmation_ref: Option<String>,
    #[serde(default)]
    pub needs_rsvp: bool,
    pub confidence: f64,
    pub uid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caldav_href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caldav_etag: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalDavConnectionData {
    pub url: String,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for CalDavConnectionData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CalDavConnectionData")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalDavStatusData {
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    pub synced_events: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalDavEventData {
    pub uid: String,
    pub href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at_utc: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at_utc: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tzid: Option<String>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rrule: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalDavWriteData {
    pub message_id: MessageId,
    pub action: String,
    pub dry_run: bool,
    pub uid: String,
    pub title: String,
    pub stage: String,
    pub source_kind: String,
    pub target_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    pub created: bool,
    pub ics_bytes: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CalendarInviteActionData {
    Accept,
    Tentative,
    Decline,
}

impl CalendarInviteActionData {
    pub const fn partstat(self) -> &'static str {
        match self {
            Self::Accept => "ACCEPTED",
            Self::Tentative => "TENTATIVE",
            Self::Decline => "DECLINED",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Accept => "Accepted",
            Self::Tentative => "Tentative",
            Self::Decline => "Declined",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalendarInviteResponsePreview {
    pub message_id: MessageId,
    pub action: CalendarInviteActionData,
    pub attendee_email: String,
    pub organizer_email: String,
    pub subject: String,
    pub body_text: String,
    pub ics: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CalendarInviteResponseResult {
    pub message_id: MessageId,
    pub action: CalendarInviteActionData,
    pub provider_message_id: Option<String>,
    pub rfc2822_message_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchExplain {
    pub requested_mode: SearchMode,
    pub executed_mode: SearchMode,
    pub semantic_query: Option<String>,
    pub lexical_window: u32,
    pub dense_window: Option<u32>,
    pub lexical_candidates: u32,
    pub dense_candidates: u32,
    pub final_results: u32,
    pub rrf_k: Option<u32>,
    pub notes: Vec<String>,
    pub results: Vec<SearchExplainResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchExplainResult {
    pub rank: u32,
    pub message_id: MessageId,
    pub final_score: f32,
    pub lexical_rank: Option<u32>,
    pub lexical_score: Option<f32>,
    pub dense_rank: Option<u32>,
    pub dense_score: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AttachmentFile {
    pub attachment_id: AttachmentId,
    pub filename: String,
    pub path: String,
}

pub const MAX_ATTACHMENT_CHUNK_BYTES: u32 = 256 * 1024;
/// Daemon-local resource policy; provider and legacy attachment limits differ.
pub const MAX_DRAFT_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AttachmentTransferMetadata {
    pub message_id: MessageId,
    pub attachment_id: AttachmentId,
    pub filename: String,
    pub mime_type: String,
    pub length_bytes: u64,
    /// Lowercase hexadecimal SHA-256 of the complete attachment.
    pub sha256: String,
    pub max_chunk_bytes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AttachmentChunk {
    pub message_id: MessageId,
    pub attachment_id: AttachmentId,
    pub offset: u64,
    /// Standard base64 bytes; never a JSON integer array.
    pub data_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EventLogEntry {
    pub timestamp: i64,
    pub level: String,
    pub category: String,
    pub account_id: Option<AccountId>,
    pub message_id: Option<String>,
    pub rule_id: Option<String>,
    pub summary: String,
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DaemonHealthClass {
    #[default]
    Healthy,
    Degraded,
    RestartRequired,
    RepairRequired,
}

/// What `mxr doctor` turns into findings: the daemon's report and the CLI's
/// report without a daemon both build their findings from these.
pub struct DoctorFindingInputs<'a> {
    pub sync_statuses: &'a [crate::AccountSyncStatus],
    pub recent_errors: &'a [String],
    pub data_dir_exists: bool,
    pub database_exists: bool,
    pub index_exists: bool,
    pub socket_exists: bool,
    pub repair_required: bool,
    pub restart_required: bool,
    pub semantic_enabled: bool,
    pub search_worker_stopped: bool,
    pub address_cache_stale: bool,
    pub data_stats: &'a crate::DoctorDataStats,
}

/// One word for what the daemon is: the header line of `mxr status`, and what
/// `mxr doctor --check` turns into an exit code.
///
/// `degraded` is a reading the daemon could not take, not a reading of zero —
/// it empties `sync_statuses`, so without it the unhealthy-account check has
/// nothing left to look at and the same status object carries
/// `degraded: true` beside `health_class: "healthy"`.
pub fn classify_health(
    sync_statuses: &[AccountSyncStatus],
    repair_required: bool,
    restart_required: bool,
    degraded: bool,
) -> DaemonHealthClass {
    if restart_required {
        DaemonHealthClass::RestartRequired
    } else if repair_required {
        DaemonHealthClass::RepairRequired
    } else if degraded || sync_statuses.iter().any(|status| !status.healthy) {
        DaemonHealthClass::Degraded
    } else {
        DaemonHealthClass::Healthy
    }
}

impl DaemonHealthClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::RestartRequired => "restart_required",
            Self::RepairRequired => "repair_required",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum IndexFreshness {
    #[default]
    Unknown,
    Current,
    Stale,
    Disabled,
    Indexing,
    Error,
    RepairRequired,
}

impl IndexFreshness {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Current => "current",
            Self::Stale => "stale",
            Self::Disabled => "disabled",
            Self::Indexing => "indexing",
            Self::Error => "error",
            Self::RepairRequired => "repair_required",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountSyncStatus {
    pub account_id: AccountId,
    pub account_name: String,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
    pub failure_class: Option<String>,
    pub consecutive_failures: u32,
    pub backoff_until: Option<String>,
    pub sync_in_progress: bool,
    pub current_cursor_summary: Option<String>,
    pub last_synced_count: u32,
    pub healthy: bool,
    /// Live progress of the pass currently running, when one is. Held in
    /// daemon memory rather than the status row: it changes far too often to
    /// be worth a write per step, and it means nothing once the daemon that
    /// reported it is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<SyncProgressData>,
}

/// One enabled, sync-capable account selected by the global sync preview.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncTarget {
    pub account_id: AccountId,
    pub account_name: String,
    /// False means the account is configured for sync but the running daemon
    /// has no registered sync provider for it.
    pub provider_available: bool,
}

/// Whether a global sync started new work, joined work already in progress,
/// or could not start for this account.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SyncAccountResultKind {
    Started,
    Joined,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncAccountResult {
    pub account_id: AccountId,
    pub account_name: String,
    pub result: SyncAccountResultKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How far the sync pass running for an account has got.
///
/// `current` counts messages committed so far in this backfill run, carrying
/// across provider pages. `total` is the denominator when the provider can
/// say how much is left — the fake provider knows its dataset exactly, Gmail
/// and IMAP cannot count what remains without paying for it, so it stays
/// absent for them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncProgressData {
    pub current: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    pub message: String,
}

/// Default limit for `TriageSearch`.
const fn default_search_limit() -> u32 {
    50
}

/// Default limit for `ListScreenerQueue`.
const fn default_screener_limit() -> u32 {
    100
}

/// Default limit for `ListSenders`.
const fn default_sender_limit() -> u32 {
    50
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ScreenerDispositionData {
    Allow,
    Deny,
    Feed,
    PaperTrail,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScreenerDecisionData {
    pub account_id: AccountId,
    pub sender_email: String,
    pub disposition: ScreenerDispositionData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_label: Option<String>,
    pub decided_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScreenerQueueEntryData {
    pub sender_email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub message_count: u32,
    pub latest_subject: String,
    pub latest_at: chrono::DateTime<chrono::Utc>,
}

/// Severity of a doctor finding. Drives whether the CLI exits non-zero
/// (`Error`) and how the TUI styles the entry.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DoctorFindingSeverity {
    #[default]
    Info,
    Warning,
    Error,
}

/// Coarse category of a doctor finding. Lets clients group related
/// issues without parsing free text.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DoctorFindingCategory {
    #[default]
    Generic,
    Sync,
    OAuth,
    Network,
    SearchIndex,
    Semantic,
    SqliteLock,
    Storage,
    Daemon,
}

/// One actionable issue identified by `mxr doctor`. Combines a short
/// human-readable message with optional shell commands the user can
/// run to remediate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DoctorFinding {
    pub category: DoctorFindingCategory,
    pub severity: DoctorFindingSeverity,
    pub message: String,
    /// Shell-runnable suggestions the user can copy-paste. Empty when
    /// no automated remediation is available.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remediation: Vec<String>,
}

/// One draft waiting to be sent later.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScheduledSendData {
    pub draft_id: DraftId,
    pub account_id: AccountId,
    pub send_at: chrono::DateTime<chrono::Utc>,
    pub subject: String,
    #[serde(default)]
    pub to: Vec<Address>,
    #[serde(default)]
    pub cc: Vec<Address>,
    #[serde(default)]
    pub bcc: Vec<Address>,
    /// When this draft last fired, if it fired before and was then
    /// rescheduled (for example after a failed or blocked send).
    #[serde(default)]
    pub last_attempt_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Outcome of that firing: `sent`, `blocked`, `failed` or
    /// `interrupted`. The error text itself is not persisted.
    #[serde(default)]
    pub last_attempt_outcome: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SnippetData {
    pub name: String,
    pub body: String,
    #[serde(default)]
    pub vars: Vec<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// One ordered/shipped item within a delivery.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeliveryItemData {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i64>,
}

/// A tracked delivery for the Deliveries surface (CLI/web/TUI).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeliveryData {
    pub id: DeliveryId,
    pub account_id: AccountId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carrier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_number: Option<String>,
    /// Normalized lifecycle status, e.g. "in_transit", "delivered".
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_from: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_until: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub items: Vec<DeliveryItemData>,
    pub confidence: f64,
    /// Detection source: "schema" | "llm" | "heuristic".
    pub source: String,
    /// Latest contributing thread, for "open in mailbox".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    pub last_event_at: chrono::DateTime<chrono::Utc>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Source message ids (provenance), oldest first.
    #[serde(default)]
    pub message_ids: Vec<MessageId>,
}

/// Result of a `RebuildRelationshipProfiles` run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelationshipRebuildSummary {
    /// Contacts with mail in the window.
    pub contacts: u32,
    /// Contacts whose mail went to the model, or on a dry run would go on a
    /// working endpoint.
    pub model_calls: u32,
    /// Contacts whose rebuild failed.
    pub errors: u32,
    /// Whether this was a preview (no writes, no model calls).
    pub dry_run: bool,
}

/// Result of a `ScanDeliveries` run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeliveryScanSummary {
    /// Messages examined in the window.
    pub scanned: u32,
    /// Candidates the heuristic created (or would create on a dry run).
    pub created: u32,
    /// Candidates merged into an existing delivery.
    pub updated: u32,
    /// Candidates handed to the LLM for confirmation.
    pub shortlisted: u32,
    /// Messages this scan sent to the model, or on a dry run would send on
    /// a working endpoint. A message the model was not asked about (paused,
    /// backing off, privacy-blocked) does not count.
    #[serde(default)]
    pub model_calls: u32,
    /// Whether this was a preview (no writes).
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum SignatureContextData {
    New,
    Reply,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SignatureData {
    pub id: SignatureId,
    pub name: String,
    pub body: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SignatureDefaultData {
    pub kind: SignatureContextData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_email: Option<String>,
    pub signature: SignatureData,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Direction of an account's recent sync durations, compared as the median of
/// the newest finished syncs against the median of the ones before them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SyncDurationTrend {
    Slower,
    Faster,
    Steady,
}

/// One normalised failure message that recurred within an account's recent
/// sync history.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RecurringSyncError {
    pub message: String,
    pub count: u32,
    pub last_seen_at: String,
}

/// Recent `sync_log` history for one account, as `mxr doctor` reports it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountSyncHistory {
    pub account_id: AccountId,
    pub account_name: String,
    /// Rows read for this account, newest first.
    pub recent_syncs: u32,
    pub failed_syncs: u32,
    /// Rows without `finished_at`: still running, or abandoned mid-run. They
    /// never contribute to the duration fields.
    pub unfinished_syncs: u32,
    pub finished_syncs: u32,
    /// Whole seconds, since `sync_log` timestamps are stored at second
    /// resolution.
    pub median_duration_secs: Option<u64>,
    pub slowest_duration_secs: Option<u64>,
    pub latest_duration_secs: Option<u64>,
    /// `None` when either comparison window has fewer than five finished syncs.
    pub trend: Option<SyncDurationTrend>,
    pub recurring_errors: Vec<RecurringSyncError>,
}

/// What compacting the database reclaims, and what it needs to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StoreCompactionReport {
    pub database_bytes: u64,
    /// Space held by free pages, which compaction hands back to the disk.
    pub reclaimable_bytes: u64,
    /// Free disk space a rewrite needs: a temporary copy plus its WAL.
    pub required_disk_bytes: u64,
    pub available_disk_bytes: u64,
    /// Freed pages already return to the disk hourly.
    pub incremental_vacuum: bool,
    pub compacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_bytes_after: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DoctorReport {
    pub healthy: bool,
    #[serde(default)]
    pub health_class: DaemonHealthClass,
    #[serde(default)]
    pub lexical_index_freshness: IndexFreshness,
    #[serde(default)]
    pub last_successful_sync_at: Option<String>,
    #[serde(default)]
    pub lexical_last_rebuilt_at: Option<String>,
    #[serde(default)]
    pub semantic_enabled: bool,
    #[serde(default)]
    pub semantic_active_profile: Option<String>,
    #[serde(default)]
    pub semantic_index_freshness: IndexFreshness,
    #[serde(default)]
    pub semantic_last_indexed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature_health: Option<FeatureHealthReport>,
    #[serde(default)]
    pub data_stats: DoctorDataStats,
    pub data_dir_exists: bool,
    pub database_exists: bool,
    pub index_exists: bool,
    pub socket_exists: bool,
    pub socket_reachable: bool,
    pub stale_socket: bool,
    pub daemon_running: bool,
    pub daemon_pid: Option<u32>,
    #[serde(default)]
    pub daemon_protocol_version: u32,
    #[serde(default)]
    pub daemon_version: Option<String>,
    #[serde(default)]
    pub daemon_build_id: Option<String>,
    pub index_lock_held: bool,
    pub index_lock_error: Option<String>,
    #[serde(default)]
    pub restart_required: bool,
    #[serde(default)]
    pub repair_required: bool,
    pub database_path: String,
    pub database_size_bytes: u64,
    pub index_path: String,
    pub index_size_bytes: u64,
    pub log_path: String,
    pub log_size_bytes: u64,
    pub sync_statuses: Vec<AccountSyncStatus>,
    pub recent_sync_events: Vec<EventLogEntry>,
    pub recent_error_logs: Vec<String>,
    pub recommended_next_steps: Vec<String>,
    /// Structured findings: per-issue category, severity, and
    /// shell-runnable remediation steps. Replaces the freeform
    /// `recommended_next_steps` for clients that want to reason about
    /// individual problems (TUI, future agent integrations). The
    /// freeform field is preserved for backwards-compatibility.
    #[serde(default)]
    pub findings: Vec<DoctorFinding>,
    /// Per-account `sync_log` summary. Empty from a daemon that predates it.
    #[serde(default)]
    pub sync_history: Vec<AccountSyncHistory>,
    /// Active log plus rotated archives. `log_size_bytes` stays active-file only.
    #[serde(default)]
    pub log_total_bytes: u64,
    /// `logging.event_retention_days` as the daemon reads the config file now.
    /// `None` from a daemon that predates the field, or when the file cannot be
    /// read or parsed.
    #[serde(default)]
    pub history_retention_days: Option<u32>,
    /// The daemon's account-address registry failed its last rebuild, so sync
    /// writes Unknown direction until it recovers. False from a daemon that
    /// predates the field, and from a report built without a running daemon.
    #[serde(default)]
    pub address_cache_stale: bool,
    /// Counts for the process that parses mail HTML for this daemon. All zero
    /// from a daemon that predates it, and from a report built without a
    /// running daemon.
    #[serde(default)]
    pub html_helper: HtmlHelperStats,
}

/// How the HTML helper process has fared since its supervisor started. Counts
/// only; no message content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct HtmlHelperStats {
    /// Mail HTML is parsed in a helper process. False means in-process, or no
    /// running daemon to ask.
    pub installed: bool,
    pub requests: u64,
    /// Helpers started to replace one that timed out or died.
    pub restarts: u64,
    pub timeouts: u64,
    pub deaths: u64,
    pub job_errors: u64,
    /// Requests answered with the plain-text fallback instead of a parse.
    pub fallbacks: u64,
}

impl HtmlHelperStats {
    /// The one-line summary `mxr doctor` and the diagnostics page show.
    pub fn summary(&self) -> String {
        if !self.installed {
            return "not reporting (parsing in-process, or no daemon)".to_string();
        }
        format!(
            "{} fallbacks since start ({} requests, {} timeouts, {} helper deaths, {} restarts, {} job errors)",
            self.fallbacks, self.requests, self.timeouts, self.deaths, self.restarts, self.job_errors
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DoctorDataStats {
    pub accounts: u32,
    pub labels: u32,
    pub messages: u32,
    pub unread_messages: u32,
    pub starred_messages: u32,
    pub messages_with_attachments: u32,
    pub message_labels: u32,
    pub bodies: u32,
    pub attachments: u32,
    pub drafts: u32,
    pub snoozed: u32,
    pub saved_searches: u32,
    pub rules: u32,
    pub rule_logs: u32,
    pub sync_log: u32,
    pub sync_runtime_statuses: u32,
    pub event_log: u32,
    pub semantic_profiles: u32,
    pub semantic_chunks: u32,
    pub semantic_embeddings: u32,
    #[serde(default)]
    pub messages_missing_semantic_chunks: u32,
    #[serde(default)]
    pub semantic_chunks_missing_embeddings: u32,
    #[serde(default)]
    pub relationship_drifts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleTreatmentMatchData {
    pub message_id: MessageId,
    pub from: String,
    pub subject: String,
    pub before: String,
    pub after: String,
    pub reason: String,
    pub winner: Option<String>,
    pub treatment: Option<String>,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleTreatmentSelectionData {
    pub matches: Vec<RuleTreatmentMatchData>,
    pub complete: bool,
    pub scan_limit: u32,
    pub unavailable: u32,
    pub notice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleTreatmentPreviewData {
    pub token: Option<String>,
    pub applied: bool,
    pub rule_id: Option<String>,
    pub result: RuleTreatmentSelectionData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleFormData {
    #[serde(default)]
    pub account_id: Option<AccountId>,
    pub id: Option<String>,
    pub name: String,
    pub condition: String,
    pub action: String,
    pub priority: i32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountConfigData {
    pub key: String,
    pub name: String,
    pub email: String,
    #[serde(default = "default_account_enabled")]
    pub enabled: bool,
    pub sync: Option<AccountSyncConfigData>,
    pub send: Option<AccountSendConfigData>,
    pub is_default: bool,
    /// Config override for the account's colour. `None` keeps the stored
    /// slot. Upserts that omit it also keep the override already in config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<AccountColor>,
    /// Config override for the account's tag, uppercased by the daemon.
    /// `None` keeps the override already in config, or the derived tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// An account's resolved colour and tag, as the daemon shows them (blueprint 33).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountIdentityData {
    pub color: AccountColor,
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthSessionId(pub String);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthCodeData {
    pub code: String,
    pub state: String,
}

impl std::fmt::Debug for AuthCodeData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthCodeData")
            .field("code", &"<redacted>")
            .field("state", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AuthFlowData {
    #[default]
    Auto,
    Installed,
    Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AuthSessionStateData {
    Starting,
    WaitingForUser,
    Authorized,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthSessionData {
    pub session_id: AuthSessionId,
    pub state: AuthSessionStateData,
    pub flow: AuthFlowData,
    pub account_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_interval_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn default_account_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AccountSourceData {
    Runtime,
    Config,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AccountEditModeData {
    Full,
    RuntimeOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountSummaryData {
    pub account_id: AccountId,
    pub key: Option<String>,
    pub name: String,
    pub email: String,
    pub provider_kind: String,
    pub sync_kind: Option<String>,
    pub send_kind: Option<String>,
    pub enabled: bool,
    pub is_default: bool,
    pub source: AccountSourceData,
    pub editable: AccountEditModeData,
    pub sync: Option<AccountSyncConfigData>,
    pub send: Option<AccountSendConfigData>,
    #[serde(default)]
    pub capabilities: AccountCapabilitiesData,
    /// Absent from daemons older than blueprint 33, so clients draw no mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<AccountIdentityData>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountCapabilitiesData {
    pub labels: bool,
    pub server_search: bool,
    pub delta_sync: bool,
    pub push: bool,
    pub batch_operations: bool,
    pub native_thread_ids: bool,
    pub supports_send: bool,
    pub supports_local_drafts: bool,
    pub supports_server_drafts: bool,
}

impl Default for AccountCapabilitiesData {
    fn default() -> Self {
        Self {
            labels: false,
            server_search: false,
            delta_sync: false,
            push: false,
            batch_operations: false,
            native_thread_ids: false,
            supports_send: false,
            supports_local_drafts: true,
            supports_server_drafts: false,
        }
    }
}

impl From<SyncCapabilities> for AccountCapabilitiesData {
    fn from(capabilities: SyncCapabilities) -> Self {
        Self {
            labels: capabilities.mutate.labels,
            server_search: capabilities.search.server_side,
            delta_sync: capabilities.sync.delta,
            push: capabilities.push.streaming,
            batch_operations: capabilities.mutate.batch_operations,
            native_thread_ids: capabilities.sync.native_threading,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum GmailCredentialSourceData {
    #[default]
    Bundled,
    Custom,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeaderAuthResults {
    pub dmarc: Option<String>,
    pub dkim: Option<String>,
    pub spf: Option<String>,
    pub trusted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    Implicit,
    Starttls,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CompanionAppIdData {
    EmailTodos,
    Raycast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CompanionAppStateData {
    NotInstalled,
    Installing,
    Installed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CompanionAppData {
    pub id: CompanionAppIdData,
    pub name: String,
    pub description: String,
    pub state: CompanionAppStateData,
    /// Why the last install failed and what to do next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub guide_url: String,
    /// Set when only this store can install the app. Open it instead of
    /// sending `InstallCompanionApp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiscoveredProviderData {
    Gmail,
    OutlookPersonal,
    OutlookWork,
    Icloud,
    Fastmail,
    Imap,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AccountDiscoverySourceData {
    KnownDomain,
    MailServer,
    Domain,
    ProviderDatabase,
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscoveredServerData {
    pub host: String,
    pub port: u16,
    pub tls_mode: TlsMode,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountDiscoveryData {
    pub provider: DiscoveredProviderData,
    pub source: AccountDiscoverySourceData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap: Option<DiscoveredServerData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smtp: Option<DiscoveredServerData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AccountSyncConfigData {
    Gmail {
        #[serde(default)]
        credential_source: GmailCredentialSourceData,
        client_id: String,
        client_secret: Option<String>,
        token_ref: String,
    },
    Imap {
        host: String,
        port: u16,
        username: String,
        password_ref: String,
        password: Option<String>,
        #[serde(default = "default_auth_required")]
        auth_required: bool,
        use_tls: bool,
        #[serde(default = "default_imap_max_connections")]
        max_connections: usize,
        /// Hex SHA-256 of the server's leaf certificate; see the config reference.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tls_cert_sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
        tls_mode: Option<TlsMode>,
    },
    OutlookPersonal {
        client_id: Option<String>,
        token_ref: String,
    },
    OutlookWork {
        client_id: Option<String>,
        token_ref: String,
    },
    Jmap {
        session_url: String,
        username: String,
        #[serde(default)]
        password_ref: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bearer_token_ref: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bearer_token: Option<String>,
        #[serde(default = "default_auth_required")]
        auth_required: bool,
    },
    Pop3 {
        host: String,
        port: u16,
        username: String,
        password_ref: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<String>,
        #[serde(default = "default_auth_required")]
        auth_required: bool,
        #[serde(default = "default_use_tls")]
        use_tls: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
        tls_mode: Option<TlsMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tls_cert_sha256: Option<String>,
        #[serde(default = "default_leave_on_server")]
        leave_on_server: bool,
    },
    /// In-memory provider used for CLI smoke tests. Not for production use.
    Fake,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountOperationStep {
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountOperationResult {
    pub ok: bool,
    /// True when the config change was written to disk even though `ok` is
    /// false, because a later phase (runtime reload, cached mail) failed. The
    /// change is saved but not fully applied.
    #[serde(default)]
    pub saved: bool,
    pub summary: String,
    pub save: Option<AccountOperationStep>,
    pub auth: Option<AccountOperationStep>,
    pub sync: Option<AccountOperationStep>,
    pub send: Option<AccountOperationStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_code_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_code_user_code: Option<String>,
    /// SHA-256 of the IMAP server's leaf certificate, reported by an account
    /// test so it can be copied into `tls_cert_sha256`. Absent for plaintext
    /// accounts and non-IMAP accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cert_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AccountSendConfigData {
    Gmail,
    Jmap,
    OutlookPersonal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_id: Option<String>,
        token_ref: String,
    },
    OutlookWork {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_id: Option<String>,
        token_ref: String,
    },
    Smtp {
        host: String,
        port: u16,
        username: String,
        password_ref: String,
        password: Option<String>,
        #[serde(default = "default_auth_required")]
        auth_required: bool,
        use_tls: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
        tls_mode: Option<TlsMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tls_cert_sha256: Option<String>,
    },
    /// In-memory send provider for tests. Not for production use.
    Fake,
}

fn default_auth_required() -> bool {
    true
}

fn default_use_tls() -> bool {
    true
}

fn default_leave_on_server() -> bool {
    true
}

fn default_imap_max_connections() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "event")]
pub enum DaemonEvent {
    ServerStopping {
        boot_id: String,
        deadline_at: i64,
    },
    SyncCompleted {
        account_id: AccountId,
        messages_synced: u32,
    },
    SyncError {
        account_id: AccountId,
        error: String,
    },
    NewMessages {
        /// The newest arrivals, capped so one event always fits an IPC frame.
        /// A large initial backfill carries a sample, not the whole batch.
        envelopes: Vec<Envelope>,
        /// How many messages actually arrived. Equal to `envelopes.len()` for
        /// an ordinary sync; larger when the batch was capped. Additive with a
        /// serde default so an older client still decodes the event.
        ///
        /// The default cuts the other way too: an event from a pre-0.6.25
        /// daemon carries no `total` and so decodes as `0`, which is smaller
        /// than the `envelopes` it shipped with. Readers must treat
        /// `envelopes.len()` as the floor (`total.max(envelopes.len())`)
        /// rather than reporting the zero.
        #[serde(default)]
        total: usize,
    },
    /// Unread mail that is from a person or became a to-do, sent once each
    /// email has been sorted. `NewMessages` comes first and names everything
    /// that arrived; a client that notifies only for people and to-dos
    /// listens to this one instead.
    PeopleAndTodosArrived {
        account_id: AccountId,
        /// Newest first, at most 50.
        items: Vec<ArrivalItemData>,
    },
    MessageUnsnoozed {
        message_id: MessageId,
    },
    ImportantBreakthrough {
        account_id: AccountId,
        message_id: MessageId,
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_name: Option<String>,
        sender_email: String,
        subject: String,
        level: String,
        reason: String,
    },
    /// A pending auto-reminder fired because its window elapsed without
    /// a reply being detected. Carries the original outbound message
    /// the user wanted to be nudged about.
    ReminderTriggered {
        sent_message_id: MessageId,
    },
    LabelCountsUpdated {
        counts: Vec<LabelCount>,
    },
    DraftSyncUpdated {
        account_id: AccountId,
        draft_id: DraftId,
        state: DraftSyncState,
    },
    OperationStarted {
        operation_id: String,
        operation: String,
        account_id: Option<AccountId>,
        message: String,
    },
    OperationProgress {
        operation_id: String,
        operation: String,
        account_id: Option<AccountId>,
        current: u32,
        total: Option<u32>,
        message: String,
    },
    OperationCompleted {
        operation_id: String,
        operation: String,
        account_id: Option<AccountId>,
        message: String,
    },
    OperationFailed {
        operation_id: String,
        operation: String,
        account_id: Option<AccountId>,
        error: String,
        retryable: bool,
    },
    OperationCancelled {
        operation_id: String,
        operation: String,
        account_id: Option<AccountId>,
        message: String,
    },
    /// Optimistic UI rollback hint: provider/store rejected some or all of a
    /// tracked mutation (see `Request::Mutation.client_correlation_id`).
    MutationReconciliationFailed {
        client_correlation_id: String,
        error_summary: String,
    },
    /// This client's event stream lagged and the daemon dropped
    /// `skipped` broadcast events before it could deliver them (the
    /// per-client channel filled during a burst, e.g. a large bulk
    /// mutation or initial backfill). The client's cached views may now
    /// be stale, so it should do a full resync. Sent point-to-point to
    /// the affected client only — never broadcast.
    EventsLagged {
        skipped: u64,
    },
    /// A list-row gist queued by `Request::GetThreadGists { generate: true }`
    /// is written (always `status: ready`).
    ThreadGistReady {
        gist: ThreadGistData,
    },
    /// A timed reply later came back: the message is in the reply queue
    /// again and its conversation on the desk. Sent once per return, even
    /// across restarts.
    ReplyLaterReturned {
        message_id: MessageId,
    },
    /// Where mail sits changed: an email or a sender was moved, a move was
    /// undone, or new arrivals were placed. Clients refetch their modes,
    /// Now and Inbox's chips.
    /// An assistant conversation changed: a message was added, a call
    /// started, or the turn settled. Clients refetch the conversation.
    AssistantUpdated {
        conversation_id: String,
        status: AssistantStatusData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<AssistantProgressData>,
    },
    ModesChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// An account's owned addresses changed: an alias was added or removed, or
    /// the primary moved. Clients that cache anything built from the owned set
    /// (such as prepared reply recipients) must drop it.
    AccountAddressesChanged {
        account_id: AccountId,
    },
    /// A rebuild of the contacts table committed (after the debounce that
    /// follows an address change, a sync pass or a manual refresh). Clients
    /// showing analytics or contacts refetch them; the counts they hold are
    /// from before the rebuild. Names no account because the rebuild covers
    /// every account.
    ContactsRefreshed,
    /// Messages, or the labels on them, changed: archived, read, starred,
    /// moved, undone, arrived or deleted, by any client or by a sync. Sent once
    /// for a burst of changes. Clients read their lists and counts again. Names
    /// no account because it carries no mail.
    MailChanged,
    /// Any event this build has no variant for, so a client built from here on
    /// skips a newer daemon's later events instead of failing to decode the
    /// frame and dropping the connection. The daemon never sends it. Clients
    /// ignore it.
    #[serde(other)]
    Unknown,
}

impl DaemonEvent {
    pub const fn category(&self) -> IpcCategory {
        match self {
            Self::SyncCompleted { .. }
            | Self::SyncError { .. }
            | Self::NewMessages { .. }
            | Self::PeopleAndTodosArrived { .. }
            | Self::MessageUnsnoozed { .. }
            | Self::ReminderTriggered { .. }
            | Self::LabelCountsUpdated { .. }
            | Self::DraftSyncUpdated { .. } => IpcCategory::CoreMail,
            Self::ServerStopping { .. }
            | Self::OperationStarted { .. }
            | Self::OperationProgress { .. }
            | Self::OperationCompleted { .. }
            | Self::OperationFailed { .. }
            | Self::OperationCancelled { .. } => IpcCategory::AdminMaintenance,
            Self::MutationReconciliationFailed { .. }
            | Self::EventsLagged { .. }
            | Self::ThreadGistReady { .. }
            | Self::ReplyLaterReturned { .. }
            | Self::ModesChanged { .. }
            | Self::ImportantBreakthrough { .. }
            | Self::AccountAddressesChanged { .. }
            | Self::ContactsRefreshed
            | Self::MailChanged
            | Self::Unknown => IpcCategory::CoreMail,
            Self::AssistantUpdated { .. } => IpcCategory::MxrPlatform,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SequencedDaemonEvent {
    pub seq: u64,
    pub cursor: String,
    pub event: DaemonEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LabelCount {
    pub label_id: LabelId,
    pub unread_count: u32,
    pub total_count: u32,
}

/// One system mailbox's counts across a set of accounts. `role` is the wire
/// name `label_role` uses (`inbox`, `starred`, ..., `all_mail`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SystemMailboxCount {
    pub role: String,
    pub unread: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleCategoryMatchData {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub from: String,
    pub subject: String,
    pub category_id: CategoryId,
    pub category_name: String,
    pub before: bool,
    pub after: bool,
    pub manual_decision: Option<bool>,
    pub winner: Option<String>,
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleCategoriesPreviewData {
    pub applied: bool,
    pub token: Option<String>,
    pub rule_id: String,
    pub delete: bool,
    pub matches: Vec<RuleCategoryMatchData>,
    pub accounts: Vec<AccountId>,
    pub complete: bool,
    pub unavailable: u32,
    pub notice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CategoryAssignmentEffect {
    pub message_id: MessageId,
    pub category_id: CategoryId,
    pub before: bool,
    pub after: bool,
    pub reason: String,
}
