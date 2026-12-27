use crate::app::{self, AttachmentOperation};
use crate::terminal_images::HtmlImageKey;
use image::DynamicImage;
use mxr_core::types::SubscriptionSummary;
use mxr_core::{Draft, Envelope, Label, MessageBody, MessageId, MxrError, Thread, ThreadId};
use mxr_sdk::types::{
    AccountOperationResult, AccountSummaryData, AccountSyncStatus, AttachmentFile, AuthSessionData,
    BodyFailure, DaemonEvent, DeliveryData, ReplyContext, RuleFormData, ScreenerQueueEntryData,
    SenderProfileData, SnippetData, ThreadSummaryData,
};
use ratatui_image::thread::ResizeResponse;

pub(crate) enum AsyncResult {
    HtmlRendered,
    Assistant {
        call: crate::app::AssistantCall,
        result: Box<Result<mxr_sdk::Reply, MxrError>>,
    },
    SendIdentityRetained(mxr_core::AccountId, mxr_core::SendIdentity),
    ScheduledIdentityRetained(
        mxr_core::AccountId,
        mxr_core::SendIdentity,
        mxr_core::DraftId,
    ),
    Search {
        target: app::SearchTarget,
        append: bool,
        session_id: u64,
        result: Result<SearchResultData, MxrError>,
    },
    SearchCount {
        session_id: u64,
        result: Result<u32, MxrError>,
    },
    Rules(Result<Vec<serde_json::Value>, MxrError>),
    PersonalCategory {
        generation: u64,
        report_if_stale: bool,
        view_category_id: Option<mxr_core::CategoryId>,
        result: Result<Box<mxr_sdk::Reply>, MxrError>,
    },
    RuleDetail {
        request_id: u64,
        result: Result<serde_json::Value, MxrError>,
    },
    RuleHistory {
        request_id: u64,
        result: Result<Vec<serde_json::Value>, MxrError>,
    },
    RuleDryRun {
        request_id: u64,
        result: Result<Vec<serde_json::Value>, MxrError>,
    },
    RuleTreatment(Result<serde_json::Value, MxrError>),
    RuleForm {
        request_id: u64,
        result: Result<RuleFormData, MxrError>,
    },
    RuleDeleted(Result<(), MxrError>),
    RuleUpsert(Result<serde_json::Value, MxrError>),
    Diagnostics {
        request_id: u64,
        result: Box<Result<mxr_sdk::Reply, mxr_sdk::Error>>,
    },
    Recovery {
        owner: mxr_sdk::types::ArchiveWorkspaceData,
        request: mxr_sdk::Command,
        result: Box<Result<mxr_sdk::Reply, mxr_sdk::Error>>,
    },
    Status {
        request_id: u64,
        result: Result<StatusSnapshot, MxrError>,
    },
    Accounts(Result<Vec<AccountSummaryData>, MxrError>),
    Labels(Result<Vec<Label>, MxrError>),
    AllEnvelopes(Result<Vec<Envelope>, MxrError>),
    Subscriptions(Result<Vec<SubscriptionSummary>, MxrError>),
    Snoozed(Result<(Vec<mxr_core::types::Snoozed>, Vec<Envelope>), MxrError>),
    OwedReplies(
        Result<
            (
                Vec<mxr_sdk::types::OwedReplyRowData>,
                Option<mxr_sdk::types::PeopleSplitData>,
            ),
            MxrError,
        >,
    ),
    Desk(Result<crate::app::DeskPageState, MxrError>),
    FocusQueue {
        owed: Result<
            (
                mxr_sdk::types::DeskLaneData,
                mxr_sdk::types::PeopleSplitData,
            ),
            MxrError,
        >,
        reply_later: Result<Vec<Envelope>, MxrError>,
    },
    Now(
        Result<
            Box<(
                mxr_sdk::types::NowData,
                Option<mxr_sdk::types::ModeGuideData>,
            )>,
            MxrError,
        >,
    ),
    Rail(Result<mxr_sdk::types::RailData, MxrError>),
    Arrivals(Result<Box<mxr_sdk::types::ArrivalsData>, MxrError>),
    ArrivalsList(
        crate::app::ArrivalsListFetch,
        Result<Box<mxr_sdk::types::ArrivalListData>, MxrError>,
    ),
    ArrivalModes(Result<Vec<mxr_sdk::types::ArrivalItemData>, MxrError>),
    Moved(Box<mxr_sdk::types::MoveOutcomeData>, bool),
    Messages(
        Result<
            Box<(
                mxr_sdk::types::MessagesData,
                Option<mxr_sdk::types::ModeGuideData>,
            )>,
            MxrError,
        >,
    ),
    PersonPage(
        String,
        Option<mxr_core::id::ThreadId>,
        Result<Box<mxr_sdk::types::PersonPageData>, MxrError>,
    ),
    MessagesAck(Result<Box<mxr_sdk::types::AckPlanData>, MxrError>),
    NowDigestPreview(Result<mxr_sdk::types::UpdatesLetGoData, MxrError>),
    Updates(
        Result<
            Box<(
                mxr_sdk::types::UpdatesDigestData,
                Option<mxr_sdk::types::ModeGuideData>,
            )>,
            MxrError,
        >,
    ),
    ReadingEdition(
        Result<
            Box<(
                mxr_sdk::types::ReadingEditionData,
                Option<mxr_sdk::types::ModeGuideData>,
            )>,
            MxrError,
        >,
    ),
    ReadingItem(
        String,
        Result<Box<mxr_sdk::types::ReadingItemDetailData>, MxrError>,
    ),
    ReadingArticle(String, Result<mxr_sdk::types::ReadingFetchData, MxrError>),
    ReadingLetGoPreview(
        Vec<mxr_core::id::ThreadId>,
        Result<Vec<mxr_sdk::types::ModeDoneOutcomeData>, MxrError>,
    ),
    ReadingUnsubscribePreview(
        crate::app::ReadingUnsubscribeTarget,
        Result<Box<mxr_sdk::types::UnsubscribePurgeResultData>, MxrError>,
    ),
    ReadingOriginal(Result<String, MxrError>),
    UpdatesLetGoPreview(
        Result<
            (
                Option<(mxr_core::id::AccountId, String)>,
                mxr_sdk::types::UpdatesLetGoData,
            ),
            MxrError,
        >,
    ),
    LatestCodes(Result<Vec<mxr_sdk::types::OneTimeCodeData>, MxrError>),
    TodoRunway(
        Result<
            (
                mxr_sdk::types::TodoRunwayData,
                Option<mxr_sdk::types::ModeGuideData>,
            ),
            MxrError,
        >,
    ),
    TodoExpired(Result<Vec<mxr_sdk::types::TodoData>, MxrError>),
    MicrosoftTodo(Result<Box<mxr_sdk::Reply>, MxrError>),
    TodoCatchup(Result<mxr_sdk::types::TodoCatchupData, MxrError>),
    TodoCatchupPreview(Result<mxr_sdk::types::TodoChangeData, MxrError>),
    TodoResolutionPreview(
        String,
        String,
        Result<mxr_sdk::types::TodoChangeData, MxrError>,
    ),
    SweepPreview(Result<crate::app::PendingSweepConfirm, MxrError>),
    PlaceSwept(Result<(u32, Vec<String>), MxrError>),
    CalendarInvites(Result<Vec<mxr_sdk::types::CalendarInviteData>, MxrError>),
    CalendarEvents(Result<Vec<mxr_sdk::types::CalendarEventData>, MxrError>),
    CalDavEvents(Result<mxr_sdk::replies::CalDavEvents, MxrError>),
    CalendarIcsExported(Result<String, String>),
    VoiceSourceOpened(u64, Result<(Envelope, Option<MessageBody>), MxrError>),
    InviteEnvelopeOpened(Result<(Envelope, Option<MessageBody>), MxrError>),
    EmailPrefetched {
        message_id: MessageId,
        envelope: Option<Envelope>,
        body: Option<MessageBody>,
    },
    WarmMessages(
        Box<(
            mxr_sdk::types::MessagesData,
            Option<mxr_sdk::types::ModeGuideData>,
        )>,
    ),
    WarmTodoRunway(
        Box<(
            mxr_sdk::types::TodoRunwayData,
            Option<mxr_sdk::types::ModeGuideData>,
        )>,
    ),
    WarmUpdates(
        Box<(
            mxr_sdk::types::UpdatesDigestData,
            Option<mxr_sdk::types::ModeGuideData>,
        )>,
    ),
    WarmReadingEdition(
        Box<(
            mxr_sdk::types::ReadingEditionData,
            Option<mxr_sdk::types::ModeGuideData>,
        )>,
    ),
    WarmRecordsLedger(
        Box<(
            mxr_sdk::types::RecordLedgerData,
            Option<mxr_sdk::types::ModeGuideData>,
        )>,
    ),
    RecordsLedger(
        Result<
            Box<(
                mxr_sdk::types::RecordLedgerData,
                Option<mxr_sdk::types::ModeGuideData>,
            )>,
            MxrError,
        >,
    ),
    RecordsAnswer(Result<Box<mxr_sdk::types::RecordAnswerData>, MxrError>),
    RecordSubscriptions(Result<Box<mxr_sdk::types::RecordSubscriptionsData>, MxrError>),
    RecordCard(Result<Box<mxr_sdk::types::RecordData>, MxrError>),
    RecordsExport(Result<Box<mxr_sdk::types::RecordExportData>, MxrError>),
    RecordFixPreview(Result<Box<mxr_sdk::types::RecordChangeData>, MxrError>),
    RecordFilePreview(Result<Box<mxr_sdk::types::RecordChangeData>, MxrError>),
    RecordEnvelopeOpened(Result<(Envelope, Option<MessageBody>), MxrError>),
    TodoEnvelopeOpened(
        Result<(Envelope, Option<MessageBody>), MxrError>,
        Option<String>,
    ),
    Briefing(Result<mxr_sdk::types::ThreadBriefingData, MxrError>),
    Whois(Result<mxr_sdk::types::EntityExplanationData, MxrError>),
    Expert(Result<Vec<mxr_sdk::types::ExpertSuggestionData>, MxrError>),
    CommitmentCounts(std::collections::HashMap<(mxr_core::AccountId, mxr_core::ThreadId), u32>),
    AccountOperation(Result<AccountOperationResult, MxrError>),
    AccountDiscovery {
        email: String,
        result: Result<mxr_sdk::types::AccountDiscoveryData, MxrError>,
    },
    AuthSession(AuthSessionData),
    BugReport(Result<String, MxrError>),
    BugReportSaved(Result<std::path::PathBuf, String>),
    BrowserOpened(Result<std::path::PathBuf, String>),
    AttachmentFile {
        operation: AttachmentOperation,
        result: Result<AttachmentFile, MxrError>,
    },
    LabelEnvelopes(Result<Vec<Envelope>, MxrError>),
    Bodies {
        requested: Vec<MessageId>,
        result: Result<(Vec<MessageBody>, Vec<BodyFailure>), MxrError>,
    },
    HtmlImageAssets {
        message_id: MessageId,
        allow_remote: bool,
        result: Result<Vec<mxr_core::types::HtmlImageAsset>, MxrError>,
    },
    HtmlImageDecoded {
        key: HtmlImageKey,
        result: Result<DynamicImage, MxrError>,
    },
    HtmlImageResized {
        key: HtmlImageKey,
        result: Result<ResizeResponse, MxrError>,
    },
    Thread {
        thread_id: ThreadId,
        request_id: u64,
        result: Result<(Thread, Vec<Envelope>, Option<ThreadSummaryData>), MxrError>,
    },
    MutationResult {
        id: app::MutationId,
        best_effort: bool,
        retry: Option<Box<app::QueuedMutation>>,
        sync_request_pending_failure: bool,
        outcome: Box<Result<app::MutationEffect, MxrError>>,
    },
    ComposeReady(Result<ComposeReadyData, MxrError>),
    ReplyContextWarmed {
        message_id: MessageId,
        generation: u64,
        reply: Box<Result<ReplyContext, MxrError>>,
        reply_all: Box<Result<ReplyContext, MxrError>>,
    },
    ExportResult(Result<String, String>),
    Unsubscribe(Result<UnsubscribeResultData, MxrError>),
    DraftCleanup {
        path: std::path::PathBuf,
        result: Result<(), String>,
    },
    LocalStateSaved(Result<(), String>),
    DaemonEvent(DaemonEvent),
    SyncBatch(Vec<mxr_sdk::types::SyncAccountResult>),
    WorkspaceOwner(mxr_sdk::types::ArchiveWorkspaceData),
    ConnectionState(app::ConnectionState),
    #[expect(
        dead_code,
        reason = "background producers can report through this path"
    )]
    ReportedError(app::UserError),
    UndoCaptured(app::MutationId, app::PendingUndo),
    SavedSearchMutation(Result<(), MxrError>),
    SavedSearchListRefreshed(Result<Vec<mxr_core::types::SavedSearch>, MxrError>),
    SavedSearchUnreadCountsRefreshed(
        Result<std::collections::HashMap<mxr_core::id::SavedSearchId, u32>, MxrError>,
    ),
    SemanticOperationResult(Result<(), MxrError>),
    PlatformModalLoaded {
        send_recovery_preview: Option<(mxr_core::AccountId, String, String)>,
        compose: Option<Box<app::PendingSend>>,
        title: String,
        result: Result<String, MxrError>,
    },
    ComposeAssistLoaded {
        pending: Box<app::PendingSend>,
        model: Option<String>,
        request_id: u64,
        result: Result<mxr_sdk::types::ComposeProposalData, MxrError>,
    },
    ComposeModelsLoaded {
        pending: Box<app::PendingSend>,
        purpose: app::ComposeModelPickerPurpose,
        result: Result<mxr_sdk::types::AssistantModelsData, MxrError>,
    },
    ComposeAssistAccepted {
        pending: Box<app::PendingSend>,
        request_id: u64,
        reopen_editor: bool,
        result: Result<
            (
                mxr_core::Draft,
                Result<mxr_core::DraftSafetyReport, MxrError>,
            ),
            MxrError,
        >,
    },
    AnalyticsResult {
        view: app::AnalyticsView,
        result: Box<Result<AnalyticsResultPayload, MxrError>>,
    },
    SnippetsList(Result<Vec<SnippetData>, MxrError>),
    ReplyQueueList(Result<Vec<Envelope>, MxrError>),
    DeliveriesList(Result<Vec<DeliveryData>, MxrError>),
    DeliveryChanged {
        change: crate::app::delivery_actions::DeliveryChange,
        changed: Result<(), MxrError>,
        result: Result<Vec<DeliveryData>, MxrError>,
    },
    DeliveryThreadOpened(Result<Vec<Envelope>, MxrError>),
    AssistantThreadOpened(Result<Vec<Envelope>, MxrError>),
    ActivityList(Result<Vec<mxr_sdk::types::ActivityEntry>, MxrError>),
    ActivityPauseToggled(Result<bool, MxrError>),
    SenderProfileLoaded {
        email: String,
        result: Box<Result<Option<SenderProfileData>, MxrError>>,
    },
    ScreenerQueueLoaded {
        account_id: mxr_core::AccountId,
        result: Result<Vec<ScreenerQueueEntryData>, MxrError>,
    },
    ScreenerDecisionApplied {
        account_id: mxr_core::AccountId,
        sender_email: String,
        result: Result<(), MxrError>,
    },
    ThreadSummaryLoaded {
        thread_id: mxr_core::ThreadId,
        result: Result<(String, String), MxrError>,
    },
    ThreadContextLoaded {
        thread_id: mxr_core::ThreadId,
        result: Result<Box<mxr_sdk::types::ThreadContextData>, MxrError>,
    },
    PromisesDetected {
        message_id: mxr_core::MessageId,
        result: Result<Box<mxr_sdk::types::PromiseDetectionData>, MxrError>,
    },
    RowGistsLoaded {
        thread_ids: Vec<mxr_core::ThreadId>,
        epoch: u64,
        result: Result<Box<mxr_sdk::types::ThreadGistBatchData>, MxrError>,
    },
    ThreadGistLoaded {
        thread_id: mxr_core::ThreadId,
        result: Result<Box<mxr_sdk::types::ThreadGistData>, MxrError>,
    },
    StoredDraftsLoaded(Result<(Vec<Draft>, Vec<mxr_sdk::types::ScheduledSendData>), MxrError>),
    StoredDraftUnscheduled {
        draft_id: mxr_core::DraftId,
        result: Result<(), MxrError>,
    },
    StoredDraftDeleted {
        draft_id: mxr_core::DraftId,
        result: Result<(), MxrError>,
    },
    StoredDraftPushed {
        draft_id: mxr_core::DraftId,
        provider: String,
        result: Result<(), MxrError>,
    },
    DraftEditReady(Result<DraftEditReadyData, MxrError>),
}

#[derive(Debug, Clone)]
pub(crate) enum AnalyticsResultPayload {
    Storage(Vec<mxr_core::types::StorageBucket>),
    LargestMessages(Vec<mxr_core::types::LargestMessageRow>),
    Stale(Vec<mxr_core::types::StaleThreadRow>),
    Asymmetry(Vec<mxr_core::types::ContactAsymmetryRow>),
    Decay(Vec<mxr_core::types::ContactDecayRow>),
    CadenceDrift(Vec<mxr_sdk::types::CadenceDriftRowData>),
    ResponseTime(mxr_core::types::ResponseTimeSummary),
    Subscriptions(Vec<mxr_core::types::SubscriptionSummary>),
    SearchAggregation(Vec<mxr_sdk::types::SearchAggregationRow>),
    Wrapped(Box<mxr_core::types::WrappedSummary>),
    ContactsRefreshed { rows: u32 },
}

pub(crate) struct ComposeReadyData {
    pub(crate) account_id: mxr_core::AccountId,
    pub(crate) draft_revision: Option<i64>,
    pub(crate) intent: mxr_core::DraftIntent,
    pub(crate) draft_path: std::path::PathBuf,
    pub(crate) cursor_line: usize,
    pub(crate) initial_content: String,
    pub(crate) invite_reply: Option<mxr_core::types::InlineCalendarReply>,
}

pub(crate) struct SearchResultData {
    pub(crate) envelopes: Vec<Envelope>,
    pub(crate) scores: std::collections::HashMap<MessageId, f32>,
    pub(crate) triage_verdicts: std::collections::HashMap<MessageId, String>,
    pub(crate) has_more: bool,
    pub(crate) degraded: Option<mxr_sdk::types::SearchDegraded>,
}

pub(crate) struct StatusSnapshot {
    pub(crate) uptime_secs: u64,
    pub(crate) daemon_pid: Option<u32>,
    pub(crate) accounts: Vec<String>,
    pub(crate) total_messages: u32,
    pub(crate) sync_statuses: Vec<AccountSyncStatus>,
    pub(crate) degraded: bool,
    pub(crate) indexing_power_saving: Option<mxr_sdk::types::IndexingPowerSaving>,
    pub(crate) freshness: Option<mxr_sdk::types::FreshnessData>,
}

pub(crate) struct UnsubscribeResultData {
    pub(crate) archived_ids: Vec<MessageId>,
    pub(crate) message: String,
}

pub(crate) struct DraftEditReadyData {
    pub(crate) existing: Box<Draft>,
    pub(crate) path: std::path::PathBuf,
}
