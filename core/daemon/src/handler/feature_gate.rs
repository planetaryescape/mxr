use mxr_config::MxrConfig;
use mxr_protocol::{ModeKindData, Request};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DaemonFeature {
    Modes,
    Messages,
    Todos,
    Notices,
    Newsletters,
    Records,
    Deliveries,
    Snooze,
    Reminders,
    Screener,
    Relationships,
    Assistant,
    Humanizer,
    Safety,
}

impl DaemonFeature {
    fn disabled_reason(self, config: &MxrConfig) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Modes => (!config.modes_enabled()).then_some(("modes", "modes.enabled")),
            Self::Messages => {
                if !config.modes_enabled() {
                    Some(("messages", "modes.enabled"))
                } else if !config.messages.enabled {
                    Some(("messages", "messages.enabled"))
                } else {
                    None
                }
            }
            Self::Todos => {
                if !config.modes_enabled() {
                    Some(("todos", "modes.enabled"))
                } else if !config.todo.enabled {
                    Some(("todos", "todos.enabled"))
                } else {
                    None
                }
            }
            Self::Notices => {
                if !config.modes_enabled() {
                    Some(("notices", "modes.enabled"))
                } else if !config.updates.enabled {
                    Some(("notices", "notices.enabled"))
                } else {
                    None
                }
            }
            Self::Newsletters => {
                if !config.modes_enabled() {
                    Some(("newsletters", "modes.enabled"))
                } else if !config.reading.enabled {
                    Some(("newsletters", "newsletters.enabled"))
                } else {
                    None
                }
            }
            Self::Records => {
                if !config.modes_enabled() {
                    Some(("records", "modes.enabled"))
                } else if !config.records.enabled {
                    Some(("records", "records.enabled"))
                } else {
                    None
                }
            }
            Self::Deliveries => {
                (!config.deliveries_enabled()).then_some(("deliveries", "deliveries.enabled"))
            }
            Self::Snooze => (!config.snooze_enabled()).then_some(("snooze", "snooze.enabled")),
            Self::Reminders => {
                (!config.reminders_enabled()).then_some(("reminders", "reminders.enabled"))
            }
            Self::Screener => {
                (!config.screener_enabled()).then_some(("screener", "screener.enabled"))
            }
            Self::Relationships => (!config.relationships_enabled())
                .then_some(("relationships", "relationships.enabled")),
            Self::Assistant => {
                (!config.assistant_enabled()).then_some(("assistant", "assistant.enabled"))
            }
            Self::Humanizer => {
                (!config.humanizer_enabled()).then_some(("humanizer", "humanizer.enabled"))
            }
            Self::Safety => (!config.safety_enabled()).then_some(("safety", "safety.enabled")),
        }
    }
}

pub(super) fn enforce(config: &MxrConfig, req: &Request) -> Result<(), String> {
    let Some(feature) = required_feature(req) else {
        return Ok(());
    };
    let Some((name, key)) = feature.disabled_reason(config) else {
        return Ok(());
    };
    Err(format!(
        "The `{name}` module is disabled in config (`{key} = false`). Run `mxr config set {key} true` and restart the daemon to enable it."
    ))
}

fn mode_feature(mode: ModeKindData) -> DaemonFeature {
    match mode {
        ModeKindData::Messages => DaemonFeature::Messages,
        ModeKindData::Todo => DaemonFeature::Todos,
        ModeKindData::Updates => DaemonFeature::Notices,
        ModeKindData::Reading => DaemonFeature::Newsletters,
        ModeKindData::Archive => DaemonFeature::Records,
    }
}

pub(super) fn required_feature(req: &Request) -> Option<DaemonFeature> {
    match req {
        Request::RemoteRead { request, .. } => required_feature(request),

        Request::GetNow { .. }
        | Request::GetDesk { .. }
        | Request::DismissDeskThreads { .. }
        | Request::RestoreDeskThreads { .. }
        | Request::ResolveDeskItems { .. }
        | Request::ListPlace { .. }
        | Request::SweepPlace { .. }
        | Request::GetMessageKind { .. }
        | Request::GetArrivals { .. }
        | Request::ListArrivals { .. }
        | Request::GetArrivalModes { .. }
        | Request::GetModeGuide { .. }
        | Request::GetModeMembership { .. }
        | Request::SetModeRowSeen { .. }
        | Request::MoveMessage { .. }
        | Request::UndoMove { .. }
        | Request::GetRail { .. }
        | Request::GetFreshness { .. }
        | Request::ClassifyReport { .. }
        | Request::ClassifyCompare { .. }
        | Request::ClassifyEval { .. }
        | Request::ListCorrections { .. }
        | Request::SetSenderKind { .. }
        | Request::DismissImportance { .. } => Some(DaemonFeature::Modes),

        Request::SetModeDone { mode, .. } => Some(mode_feature(*mode)),

        Request::ListMessages { .. }
        | Request::GetPerson { .. }
        | Request::ListMergeSuggestions { .. }
        | Request::MergePeople { .. }
        | Request::SplitPerson { .. }
        | Request::AckMessage { .. } => Some(DaemonFeature::Messages),

        Request::GetTodoRunway { .. }
        | Request::ListTodos { .. }
        | Request::GetTodo { .. }
        | Request::GetTodoPaymentDetails { .. }
        | Request::GetTodoCatchup { .. }
        | Request::SetTodoState { .. }
        | Request::CorrectTodo { .. }
        | Request::UndoTodoCorrection { .. }
        | Request::ResolveTodoSuggestion { .. }
        | Request::ScheduleTodo { .. }
        | Request::UpdateTodo { .. }
        | Request::CreateTodo { .. }
        | Request::SetTodoCatchup { .. }
        | Request::RecordPromise { .. }
        | Request::GetMicrosoftTodoStatus
        | Request::SendTodoToMicrosoft { .. }
        | Request::SyncMicrosoftTodos { .. } => Some(DaemonFeature::Todos),

        Request::GetUpdatesDigest { .. }
        | Request::LetGoDigest { .. }
        | Request::SetUpdateSource { .. } => Some(DaemonFeature::Notices),

        Request::GetReadingEdition { .. }
        | Request::GetReadingItem { .. }
        | Request::SetReadingLater { .. }
        | Request::RecordReadingEngagement { .. }
        | Request::FetchArticle { .. }
        | Request::SaveHighlight { .. }
        | Request::UpdateHighlight { .. }
        | Request::RemoveHighlight { .. }
        | Request::ExportReadingHighlights { .. }
        | Request::SetReadingSource { .. }
        | Request::GetMarginaliaStatus
        | Request::SetMarginaliaConnection { .. }
        | Request::SendReadingToMarginalia { .. }
        | Request::SyncMarginaliaHighlights { .. } => Some(DaemonFeature::Newsletters),

        Request::ListRecords { .. }
        | Request::ListRecordSubscriptions { .. }
        | Request::GetRecord { .. }
        | Request::AnswerFromRecords { .. }
        | Request::ExportRecords { .. }
        | Request::SetRecordField { .. }
        | Request::DismissRecord { .. }
        | Request::FileRecord { .. }
        | Request::SetRecordSender { .. } => Some(DaemonFeature::Records),

        Request::ListDeliveries { .. }
        | Request::GetDelivery { .. }
        | Request::ResolveDelivery { .. }
        | Request::DismissDelivery { .. }
        | Request::ReopenDelivery { .. }
        | Request::ScanDeliveries { .. } => Some(DaemonFeature::Deliveries),

        Request::Snooze { .. } | Request::Unsnooze { .. } | Request::ListSnoozed => {
            Some(DaemonFeature::Snooze)
        }

        Request::SetAutoReminder { .. }
        | Request::CancelAutoReminder { .. }
        | Request::DeferThreads { .. }
        | Request::ListReplyQueue
        | Request::SetReplyLater { .. }
        | Request::ListOwedReplies { .. } => Some(DaemonFeature::Reminders),

        Request::ListScreenerQueue { .. }
        | Request::ListScreenerDecisions { .. }
        | Request::SetScreenerDecision { .. }
        | Request::ClearScreenerDecision { .. } => Some(DaemonFeature::Screener),

        Request::GetSenderProfile { .. }
        | Request::ListSenders { .. }
        | Request::GetRelationshipProfile { .. }
        | Request::RebuildRelationshipProfile { .. }
        | Request::RebuildRelationshipProfiles { .. }
        | Request::ListCommitments { .. }
        | Request::ResolveCommitment { .. }
        | Request::ReopenCommitment { .. }
        | Request::GetUserVoice { .. }
        | Request::RebuildUserVoice { .. }
        | Request::RefreshContacts
        | Request::RebuildAnalytics
        | Request::RecomputeLinkCounts
        | Request::Wrapped { .. }
        | Request::ListStaleThreads { .. }
        | Request::ListContactAsymmetry { .. }
        | Request::ListContactDecay { .. }
        | Request::ListResponseTime { .. }
        | Request::GetThreadBriefing { .. }
        | Request::GetRecipientBriefing { .. }
        | Request::SendTimeRecommendation { .. }
        | Request::ListCadenceWatch { .. }
        | Request::ListCadenceDrift { .. }
        | Request::WatchCadence { .. }
        | Request::UnwatchCadence { .. } => Some(DaemonFeature::Relationships),

        Request::GetAssistantAvailability
        | Request::GetAssistantModels
        | Request::SetAssistantModel { .. }
        | Request::ListAssistantConversations { .. }
        | Request::GetAssistantConversation { .. }
        | Request::GetAssistantStepRows { .. }
        | Request::AssistantSend { .. }
        | Request::AssistantDecide { .. }
        | Request::AssistantCancel { .. }
        | Request::DeleteAssistantConversation { .. }
        | Request::SetAssistantAutoApprove { .. } => Some(DaemonFeature::Assistant),

        Request::HumanizerScore { .. } | Request::HumanizerRewrite { .. } => {
            Some(DaemonFeature::Humanizer)
        }

        Request::CheckDraftSafety { .. } => Some(DaemonFeature::Safety),

        Request::GetRemoteReady
        | Request::RemoteAuthority { .. }
        | Request::PreviewDraft { .. }
        | Request::UpdateKeys { .. }
        | Request::RespondInvite { .. }
        | Request::RemoveAccountConfig { .. }
        | Request::AddAccountAddress { .. }
        | Request::RemoveAccountAddress { .. }
        | Request::SetPrimaryAccountAddress { .. }
        | Request::SetLlmKey { .. }
        | Request::RemoveLlmKey { .. }
        | Request::Unsubscribe { .. }
        | Request::UnsubscribePurge { .. }
        | Request::CommitUnsubscribePreview { .. }
        | Request::PlanUnsubscribe { .. }
        | Request::RedactActivity { .. }
        | Request::PruneActivity { .. }
        | Request::SetAccountIdentity { .. }
        | Request::GetRecoveryStatus
        | Request::ActivateRecovery { .. }
        | Request::PrepareRecoveredDraft { .. }
        | Request::ListEnvelopes { .. }
        | Request::ListEnvelopesByIds { .. }
        | Request::GetEnvelope { .. }
        | Request::GetBody { .. }
        | Request::GetInvite { .. }
        | Request::ListInvites { .. }
        | Request::ListCalendarEvents { .. }
        | Request::ExportCalendarIcs { .. }
        | Request::GetCalDavStatus
        | Request::ListCalDavEvents { .. }
        | Request::SetCalDavConnection { .. }
        | Request::PushCalendarEventCalDav { .. }
        | Request::DeleteCalendarEventCalDav { .. }
        | Request::PrepareInviteResponse { .. }
        | Request::BackfillCalendarInvites { .. }
        | Request::MarkInviteAnswered { .. }
        | Request::ListBodies { .. }
        | Request::GetThread { .. }
        | Request::ListThreads { .. }
        | Request::ListLabels { .. }
        | Request::CreateLabel { .. }
        | Request::RenameLabel { .. }
        | Request::DeleteLabel { .. }
        | Request::SystemMailboxCounts { .. }
        | Request::ListCategories { .. }
        | Request::PreviewCategoryName { .. }
        | Request::CreateCategory { .. }
        | Request::RenameCategory { .. }
        | Request::DeleteCategory { .. }
        | Request::ListCategoryMessages { .. }
        | Request::GetCategoryMemberships { .. }
        | Request::PreviewCategoryMembership { .. }
        | Request::ApplyCategoryMembership { .. }
        | Request::UndoCategoryMembership { .. }
        | Request::PreviewDeleteCategory { .. }
        | Request::ExplainCategoryMembership { .. }
        | Request::RuleTreatment { .. }
        | Request::RuleCategories { .. }
        | Request::ListRules
        | Request::GetRule { .. }
        | Request::GetRuleForm { .. }
        | Request::UpsertRule { .. }
        | Request::UpsertRuleForm { .. }
        | Request::DeleteRule { .. }
        | Request::DryRunRules { .. }
        | Request::ListRuleHistory { .. }
        | Request::ListAccounts
        | Request::ListAccountsConfig
        | Request::AuthorizeAccountConfig { .. }
        | Request::StartAuthSession { .. }
        | Request::CancelAuthSession { .. }
        | Request::CompleteAuthSession { .. }
        | Request::GetAuthSession { .. }
        | Request::UpsertAccountConfig { .. }
        | Request::SetDefaultAccount { .. }
        | Request::TestAccountConfig { .. }
        | Request::DiscoverAccountSettings { .. }
        | Request::ListCompanionApps
        | Request::InstallCompanionApp { .. }
        | Request::DisableAccountConfig { .. }
        | Request::RepairAccountConfig { .. }
        | Request::ListEvents { .. }
        | Request::ListEventCategories
        | Request::CountEvents { .. }
        | Request::GetLogs { .. }
        | Request::GetDoctorReport
        | Request::GenerateBugReport { .. }
        | Request::Search { .. }
        | Request::Count { .. }
        | Request::SearchAggregation { .. }
        | Request::GetSyncStatus { .. }
        | Request::PreviewSyncAll
        | Request::SyncNow { .. }
        | Request::SyncAll
        | Request::GetHeaders { .. }
        | Request::ListSavedSearches
        | Request::ListSavedSearchUnreadCounts
        | Request::CreateSavedSearch { .. }
        | Request::DeleteSavedSearch { .. }
        | Request::UpdateSavedSearch { .. }
        | Request::RunSavedSearch { .. }
        | Request::ListSubscriptions { .. }
        | Request::ListStorageBreakdown { .. }
        | Request::ListLargestMessages { .. }
        | Request::ListAccountAddresses { .. }
        | Request::GetLlmStatus
        | Request::GetLlmConfig
        | Request::UpdateLlmConfig { .. }
        | Request::ReloadLlmConfig
        | Request::GetNotificationChimes
        | Request::UpdateNotificationChimes { .. }
        | Request::PatchNotificationChimes { .. }
        | Request::PreviewNotificationChime { .. }
        | Request::ResolveTime { .. }
        | Request::GetSemanticStatus
        | Request::EnableSemantic { .. }
        | Request::InstallSemanticProfile { .. }
        | Request::UseSemanticProfile { .. }
        | Request::ReindexSemantic { .. }
        | Request::BackfillSemantic
        | Request::GetArchiveWorkspace
        | Request::GetArchiveOperation { .. }
        | Request::PreviewArchive { .. }
        | Request::SubmitArchive { .. }
        | Request::Mutation { .. }
        | Request::StartMutationJob { .. }
        | Request::StartSelectionJob { .. }
        | Request::ListJobs
        | Request::GetJob { .. }
        | Request::UndoPreview { .. }
        | Request::UndoMutation { .. }
        | Request::ListSnippets
        | Request::SetSnippet { .. }
        | Request::DeleteSnippet { .. }
        | Request::GetKeymap
        | Request::GetComposeModels
        | Request::ListOneTimeCodes { .. }
        | Request::ListSignatures
        | Request::ListSignatureDefaults
        | Request::ResolveSignature { .. }
        | Request::SetSignature { .. }
        | Request::DeleteSignature { .. }
        | Request::SetSignatureDefault { .. }
        | Request::ClearSignatureDefault { .. }
        | Request::SummarizeThread { .. }
        | Request::TriageSearch { .. }
        | Request::DraftCompose { .. }
        | Request::DraftRefine { .. }
        | Request::ComposeAssist { .. }
        | Request::ApplyComposeProposal { .. }
        | Request::DraftEval { .. }
        | Request::DraftEvalQuick
        | Request::PrepareReply { .. }
        | Request::EnsureReplyDraft { .. }
        | Request::SetReplyDraftAudience { .. }
        | Request::PrepareForward { .. }
        | Request::ResolveSendFrom { .. }
        | Request::PreviewSelection { .. }
        | Request::ListDecisionLog { .. }
        | Request::GetDecision { .. }
        | Request::RebuildDecisionLog { .. }
        | Request::GetThreadContext { .. }
        | Request::GetThreadPreviews { .. }
        | Request::GetThreadGist { .. }
        | Request::GetThreadGists { .. }
        | Request::DetectPromises { .. }
        | Request::ExtractDraftCommitments { .. }
        | Request::SuggestCollaborators { .. }
        | Request::FindExpert { .. }
        | Request::ExplainEntity { .. }
        | Request::ArchiveAsk { .. }
        | Request::ListDrafts
        | Request::GetDraft { .. }
        | Request::SaveDraft { .. }
        | Request::SaveDraftToServer { .. }
        | Request::UpdateDraft { .. }
        | Request::DeleteDraft { .. }
        | Request::ListDraftSyncStatuses { .. }
        | Request::GetDraftSyncStatus { .. }
        | Request::RetryDraftSync { .. }
        | Request::ResolveDraftConflict { .. }
        | Request::ListScheduledSends { .. }
        | Request::ScheduleSend { .. }
        | Request::CancelScheduledSend { .. }
        | Request::ListOrphanedDrafts
        | Request::ResetOrphanedDraft { .. }
        | Request::SendDraft { .. }
        | Request::SendStoredDraft { .. }
        | Request::GetSendOutcome { .. }
        | Request::RecoverSendOutcome { .. }
        | Request::CompactStore { .. }
        | Request::ExportThread { .. }
        | Request::ExportSearch { .. }
        | Request::DownloadAttachment { .. }
        | Request::GetAttachmentTransferMetadata { .. }
        | Request::ReadAttachmentChunk { .. }
        | Request::ReadInlineImage { .. }
        | Request::OpenAttachment { .. }
        | Request::GetHtmlImageAssets { .. }
        | Request::PreviewDraftAttachment { .. }
        | Request::BeginDraftAttachment { .. }
        | Request::WriteDraftAttachmentChunk { .. }
        | Request::FinalizeDraftAttachment { .. }
        | Request::GetStatus
        | Request::GetDaemonIdentity
        | Request::GetEventChanges { .. }
        | Request::Ping
        | Request::DeclareClient { .. }
        | Request::RestrictToLocalReads
        | Request::Authenticate { .. }
        | Request::Shutdown
        | Request::SetFlags { .. }
        | Request::SetKeywords { .. }
        | Request::PinMessages { .. }
        | Request::SetHintSeen { .. }
        | Request::ListActivity { .. }
        | Request::CountActivity { .. }
        | Request::ActivityStats { .. }
        | Request::ExportActivity { .. }
        | Request::PauseActivity { .. }
        | Request::ResumeActivity
        | Request::ListSavedActivityFilters
        | Request::GetSavedActivityFilter { .. }
        | Request::UpsertSavedActivityFilter { .. }
        | Request::DeleteSavedActivityFilter { .. } => None,
    }
}
