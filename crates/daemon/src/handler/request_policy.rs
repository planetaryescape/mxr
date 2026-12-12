use mxr_protocol::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestClass {
    Read,
    DraftOnly,
    Send,
    Mutate,
    Destructive,
    Admin,
}

pub(super) fn classify_request(req: &Request) -> RequestClass {
    use RequestClass::{Admin, Destructive, DraftOnly, Mutate, Read, Send};
    match req {
        Request::RemoteRead { .. } | Request::GetRemoteReady | Request::PreviewDraft { .. } => Read,
        Request::UpdateKeys { dry_run: true, .. } => Read,
        Request::SetAccountIdentity { dry_run: true, .. } => Read,
        Request::RemoteAuthority { request } if request.is_read_only() => Read,
        Request::RemoteAuthority { .. } => Admin,
        Request::GetRecoveryStatus
        | Request::ActivateRecovery { dry_run: true, .. }
        | Request::PrepareRecoveredDraft { dry_run: true, .. } => Read,
        Request::ActivateRecovery { .. } | Request::PrepareRecoveredDraft { .. } => Admin,
        Request::ResolveTodoSuggestion {
            action, dry_run, ..
        } if *dry_run || matches!(action, mxr_protocol::TodoResolutionActionData::Preview) => Read,
        Request::ListEnvelopes { .. }
        | Request::ListEnvelopesByIds { .. }
        | Request::PlanUnsubscribe { .. }
        | Request::GetEnvelope { .. }
        | Request::GetBody { .. }
        | Request::GetInvite { .. }
        | Request::ListInvites { .. }
        | Request::PrepareInviteResponse { .. }
        | Request::ListBodies { .. }
        | Request::GetThread { .. }
        | Request::ListThreads { .. }
        | Request::ListLabels { .. }
        | Request::SystemMailboxCounts { .. }
        | Request::ListCategories { .. }
        | Request::PreviewCategoryName { .. }
        | Request::ListCategoryMessages { .. }
        | Request::GetCategoryMemberships { .. }
        | Request::PreviewCategoryMembership { .. }
        | Request::PreviewDeleteCategory { .. }
        | Request::RuleTreatment {
            preview_token: None,
            ..
        }
        | Request::RuleCategories {
            preview_token: None,
            ..
        }
        | Request::ExplainCategoryMembership { .. }
        | Request::ListRules
        | Request::ListAccounts
        | Request::ListAccountsConfig
        | Request::GetAuthSession { .. }
        | Request::GetRule { .. }
        | Request::GetRuleForm { .. }
        | Request::DryRunRules { .. }
        | Request::ListEvents { .. }
        | Request::GetLogs { .. }
        | Request::GetDoctorReport
        | Request::GenerateBugReport { .. }
        | Request::ListRuleHistory { .. }
        | Request::Search { .. }
        | Request::GetSyncStatus { .. }
        | Request::PreviewSyncAll
        | Request::Count { .. }
        | Request::SearchAggregation { .. }
        | Request::GetHeaders { .. }
        | Request::ListSavedSearches
        | Request::ListSavedSearchUnreadCounts
        | Request::ListSubscriptions { .. }
        | Request::ListStorageBreakdown { .. }
        | Request::ListLargestMessages { .. }
        | Request::Wrapped { .. }
        | Request::ListStaleThreads { .. }
        | Request::ListContactAsymmetry { .. }
        | Request::ListContactDecay { .. }
        | Request::ListResponseTime { .. }
        | Request::ListAccountAddresses { .. }
        | Request::GetLlmStatus
        | Request::GetLlmConfig
        | Request::GetNotificationChimes
        | Request::ResolveTime { .. }
        | Request::GetSemanticStatus
        | Request::RunSavedSearch { .. }
        | Request::GetArchiveWorkspace
        | Request::GetArchiveOperation { .. }
        | Request::PreviewArchive { .. }
        | Request::ListJobs
        | Request::GetJob { .. }
        | Request::UndoPreview { .. }
        | Request::ListSnoozed
        | Request::ListReplyQueue
        | Request::ListSnippets
        | Request::ListDeliveries { .. }
        | Request::GetDelivery { .. }
        | Request::GetTodoRunway { .. }
        | Request::ListTodos { .. }
        | Request::GetTodo { .. }
        | Request::GetTodoCatchup { .. }
        | Request::GetModeGuide { .. }
        | Request::GetKeymap
        | Request::ListRecords { .. }
        | Request::ListRecordSubscriptions { .. }
        | Request::GetRecord { .. }
        | Request::AnswerFromRecords { .. }
        | Request::ExportRecords { .. }
        | Request::GetNow { .. }
        | Request::GetArrivals { .. }
        | Request::ListArrivals { .. }
        | Request::GetArrivalModes { .. }
        | Request::ClassifyReport { .. }
        | Request::ClassifyCompare { .. }
        | Request::ClassifyEval { .. }
        | Request::ListCorrections { .. }
        | Request::GetRail { .. }
        | Request::GetFreshness { .. }
        | Request::GetModeMembership { .. }
        | Request::ListMessages { .. }
        | Request::GetPerson { .. }
        | Request::ListMergeSuggestions { .. }
        | Request::GetReadingEdition {
            mark_visit: false, ..
        }
        | Request::GetReadingItem { .. }
        | Request::ExportReadingHighlights { .. }
        | Request::GetMarginaliaStatus
        | Request::GetMicrosoftTodoStatus
        | Request::SendTodoToMicrosoft { dry_run: true, .. }
        | Request::SyncMicrosoftTodos { dry_run: true, .. }
        | Request::GetAssistantAvailability
        | Request::GetAssistantModels
        | Request::GetComposeModels
        | Request::SetAssistantModel { dry_run: true, .. }
        | Request::AssistantSend { .. }
        | Request::AssistantDecide { .. }
        | Request::AssistantCancel { .. }
        | Request::ListAssistantConversations { .. }
        | Request::GetAssistantConversation { .. }
        | Request::GetAssistantStepRows { .. }
        | Request::DeleteAssistantConversation { dry_run: true, .. }
        | Request::SendReadingToMarginalia { dry_run: true, .. }
        | Request::UpdateHighlight { dry_run: true, .. }
        | Request::RemoveHighlight { dry_run: true, .. }
        | Request::ListOneTimeCodes { .. }
        | Request::GetUpdatesDigest { .. }
        | Request::ListSignatures
        | Request::ListSignatureDefaults
        | Request::ResolveSignature { .. }
        | Request::GetSenderProfile { .. }
        | Request::ListSenders { .. }
        | Request::GetRelationshipProfile { .. }
        | Request::ListCommitments { .. }
        | Request::GetUserVoice { .. }
        | Request::HumanizerScore { .. }
        | Request::HumanizerRewrite { .. }
        | Request::ListScreenerQueue { .. }
        | Request::ListScreenerDecisions { .. }
        | Request::SummarizeThread { .. }
        | Request::TriageSearch { .. }
        | Request::DraftCompose { .. }
        | Request::DraftRefine { .. }
        | Request::ComposeAssist { .. }
        | Request::DraftEval { .. }
        | Request::DraftEvalQuick
        | Request::PrepareReply { .. }
        | Request::EnsureReplyDraft { dry_run: true, .. }
        | Request::SetReplyDraftAudience { dry_run: true, .. }
        | Request::PrepareForward { .. }
        | Request::ResolveSendFrom { .. }
        | Request::ListOwedReplies { .. }
        | Request::GetDesk { .. }
        | Request::ListPlace { .. }
        | Request::GetMessageKind { .. }
        | Request::SweepPlace { dry_run: true, .. }
        | Request::PreviewSelection { .. }
        | Request::ListDecisionLog { .. }
        | Request::GetDecision { .. }
        | Request::SendTimeRecommendation { .. }
        | Request::GetThreadBriefing { .. }
        | Request::GetThreadContext { .. }
        | Request::GetThreadPreviews { .. }
        | Request::GetThreadGist { .. }
        | Request::GetThreadGists { .. }
        | Request::DetectPromises { .. }
        | Request::GetRecipientBriefing { .. }
        | Request::SuggestCollaborators { .. }
        | Request::FindExpert { .. }
        | Request::ExplainEntity { .. }
        | Request::ListCadenceWatch { .. }
        | Request::ListCadenceDrift { .. }
        | Request::ListDrafts
        | Request::ListDraftSyncStatuses { .. }
        | Request::GetDraftSyncStatus { .. }
        | Request::ListScheduledSends { .. }
        | Request::ListOrphanedDrafts
        | Request::GetSendOutcome { .. }
        | Request::RecoverSendOutcome { dry_run: true, .. }
        | Request::CompactStore { dry_run: true }
        | Request::GetDraft { .. }
        | Request::ExportThread { .. }
        | Request::ExportSearch { .. }
        | Request::PreviewDraftAttachment { .. }
        | Request::GetStatus
        | Request::GetDaemonIdentity
        | Request::Ping
        | Request::DeclareClient { .. }
        | Request::RestrictToLocalReads
        | Request::Authenticate { .. }
        | Request::ListEventCategories
        | Request::CountEvents { .. }
        | Request::ListActivity { .. }
        | Request::CountActivity { .. }
        | Request::ActivityStats { .. }
        | Request::ExportActivity { .. }
        | Request::ListSavedActivityFilters
        | Request::GetSavedActivityFilter { .. }
        | Request::SetModeRowSeen { dry_run: true, .. } => Read,

        Request::SaveDraft { .. }
        | Request::UpdateDraft { .. }
        | Request::EnsureReplyDraft { dry_run: false, .. }
        | Request::SetReplyDraftAudience { dry_run: false, .. }
        | Request::ApplyComposeProposal { .. }
        | Request::DeleteDraft { .. }
        | Request::RetryDraftSync { .. }
        | Request::ResolveDraftConflict { .. }
        | Request::BeginDraftAttachment { .. }
        | Request::WriteDraftAttachmentChunk { .. }
        | Request::FinalizeDraftAttachment { .. } => DraftOnly,

        Request::SendDraft { .. }
        | Request::SendStoredDraft { .. }
        | Request::RecoverSendOutcome { dry_run: false, .. }
        | Request::ScheduleSend { .. }
        | Request::RespondInvite { dry_run: false, .. }
        | Request::AckMessage { dry_run: false, .. }
        | Request::SendReadingToMarginalia { dry_run: false, .. }
        | Request::SendTodoToMicrosoft { dry_run: false, .. }
        | Request::SyncMicrosoftTodos { dry_run: false, .. } => Send,

        Request::RuleCategories {
            preview_token: Some(_),
            delete: true,
            ..
        }
        | Request::Mutation { .. }
        | Request::SubmitArchive { .. }
        | Request::StartMutationJob { .. }
        | Request::StartSelectionJob { .. }
        | Request::DeleteLabel { .. }
        | Request::DeleteCategory { .. }
        | Request::RemoveAccountConfig { .. }
        | Request::Unsubscribe { .. }
        | Request::UnsubscribePurge { .. }
        | Request::CommitUnsubscribePreview { .. }
        | Request::SweepPlace { dry_run: false, .. }
        | Request::RedactActivity { .. }
        | Request::PruneActivity { .. } => Destructive,

        Request::Shutdown => Admin,

        Request::RespondInvite { dry_run: true, .. }
        | Request::AckMessage { dry_run: true, .. }
        | Request::MergePeople { .. }
        | Request::SplitPerson { .. }
        | Request::BackfillCalendarInvites { .. }
        | Request::MarkInviteAnswered { .. }
        | Request::GetHtmlImageAssets { .. }
        | Request::DownloadAttachment { .. }
        | Request::GetAttachmentTransferMetadata { .. }
        | Request::ReadAttachmentChunk { .. }
        | Request::ReadInlineImage { .. }
        | Request::OpenAttachment { .. }
        | Request::CreateLabel { .. }
        | Request::RenameLabel { .. }
        | Request::CreateCategory { .. }
        | Request::RenameCategory { .. }
        | Request::ApplyCategoryMembership { .. }
        | Request::UndoCategoryMembership { .. }
        | Request::AuthorizeAccountConfig { .. }
        | Request::StartAuthSession { .. }
        | Request::CancelAuthSession { .. }
        | Request::CompleteAuthSession { .. }
        | Request::UpsertAccountConfig { .. }
        | Request::SetAccountIdentity { .. }
        | Request::SetDefaultAccount { .. }
        | Request::TestAccountConfig { .. }
        | Request::DisableAccountConfig { .. }
        | Request::RepairAccountConfig { .. }
        | Request::RuleTreatment {
            preview_token: Some(_),
            ..
        }
        | Request::RuleCategories {
            preview_token: Some(_),
            delete: false,
            ..
        }
        | Request::UpsertRule { .. }
        | Request::UpsertRuleForm { .. }
        | Request::DeleteRule { .. }
        | Request::SyncNow { .. }
        | Request::SyncAll
        | Request::SetFlags { .. }
        | Request::RefreshContacts
        | Request::RebuildAnalytics
        | Request::RecomputeLinkCounts
        | Request::CompactStore { dry_run: false }
        | Request::AddAccountAddress { .. }
        | Request::RemoveAccountAddress { .. }
        | Request::SetPrimaryAccountAddress { .. }
        | Request::UpdateLlmConfig { .. }
        | Request::ReloadLlmConfig
        | Request::SetLlmKey { .. }
        | Request::RemoveLlmKey { .. }
        | Request::UpdateNotificationChimes { .. }
        | Request::PatchNotificationChimes { .. }
        | Request::PreviewNotificationChime { .. }
        | Request::UpdateKeys { .. }
        | Request::EnableSemantic { .. }
        | Request::InstallSemanticProfile { .. }
        | Request::UseSemanticProfile { .. }
        | Request::ReindexSemantic { .. }
        | Request::BackfillSemantic
        | Request::CreateSavedSearch { .. }
        | Request::DeleteSavedSearch { .. }
        | Request::UpdateSavedSearch { .. }
        | Request::UndoMutation { .. }
        | Request::Snooze { .. }
        | Request::Unsnooze { .. }
        | Request::SetReplyLater { .. }
        | Request::DismissDeskThreads { .. }
        | Request::RestoreDeskThreads { .. }
        | Request::ResolveDeskItems { .. }
        | Request::SetModeDone { .. }
        | Request::LetGoDigest { .. }
        | Request::SetUpdateSource { .. }
        | Request::MoveMessage { .. }
        | Request::UndoMove { .. }
        | Request::DeferThreads { .. }
        | Request::SetSenderKind { .. }
        | Request::PinMessages { .. }
        | Request::SetAutoReminder { .. }
        | Request::CancelAutoReminder { .. }
        | Request::CancelScheduledSend { .. }
        | Request::SetSnippet { .. }
        | Request::DeleteSnippet { .. }
        | Request::ResolveDelivery { .. }
        | Request::DismissDelivery { .. }
        | Request::ReopenDelivery { .. }
        | Request::ScanDeliveries { .. }
        | Request::SetSignature { .. }
        | Request::DeleteSignature { .. }
        | Request::SetSignatureDefault { .. }
        | Request::ClearSignatureDefault { .. }
        | Request::RebuildRelationshipProfile { .. }
        | Request::RebuildRelationshipProfiles { .. }
        | Request::ResolveCommitment { .. }
        | Request::RecordPromise { .. }
        | Request::SetTodoState { .. }
        | Request::CorrectTodo { .. }
        | Request::UndoTodoCorrection { .. }
        | Request::ResolveTodoSuggestion { .. }
        | Request::ScheduleTodo { .. }
        | Request::UpdateTodo { .. }
        | Request::CreateTodo { .. }
        | Request::SetTodoCatchup { .. }
        | Request::SetHintSeen { .. }
        | Request::SetModeRowSeen { dry_run: false, .. }
        | Request::SetRecordField { .. }
        | Request::DismissRecord { .. }
        | Request::FileRecord { .. }
        | Request::SetRecordSender { .. }
        | Request::GetReadingEdition {
            mark_visit: true, ..
        }
        | Request::SetReadingLater { .. }
        | Request::RecordReadingEngagement { .. }
        | Request::FetchArticle { .. }
        | Request::SaveHighlight { .. }
        | Request::UpdateHighlight { dry_run: false, .. }
        | Request::RemoveHighlight { dry_run: false, .. }
        | Request::SetReadingSource { .. }
        | Request::SetMarginaliaConnection { .. }
        | Request::SyncMarginaliaHighlights { .. }
        | Request::DeleteAssistantConversation { dry_run: false, .. }
        | Request::SetAssistantAutoApprove { .. }
        | Request::SetAssistantModel { dry_run: false, .. }
        | Request::RebuildUserVoice { .. }
        | Request::SetScreenerDecision { .. }
        | Request::ClearScreenerDecision { .. }
        | Request::CheckDraftSafety { .. }
        | Request::ExtractDraftCommitments { .. }
        | Request::ArchiveAsk { .. }
        | Request::RebuildDecisionLog { .. }
        | Request::WatchCadence { .. }
        | Request::UnwatchCadence { .. }
        | Request::SaveDraftToServer { .. }
        | Request::ResetOrphanedDraft { .. }
        | Request::PauseActivity { .. }
        | Request::ResumeActivity
        | Request::UpsertSavedActivityFilter { .. }
        | Request::DeleteSavedActivityFilter { .. } => Mutate,
    }
}

pub(super) fn request_requires_send_capability(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::Send)
}

pub(super) fn request_requires_destructive_capability(req: &Request) -> bool {
    matches!(
        classify_request(req),
        RequestClass::Mutate | RequestClass::Destructive | RequestClass::Admin
    )
}

pub(super) fn request_is_draft_only(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::DraftOnly)
}

pub(super) fn request_is_read_only(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::Read)
}

pub(crate) fn request_is_abandonable(req: &Request) -> bool {
    request_is_read_only(req)
        && !matches!(
            req,
            Request::AssistantSend { .. }
                | Request::AssistantDecide { .. }
                | Request::AssistantCancel { .. }
                | Request::ExportRecords { .. }
        )
}
