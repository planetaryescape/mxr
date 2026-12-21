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
        Request::UpdateKeys { dry_run: true, .. }
        | Request::RespondInvite { dry_run: true, .. }
        | Request::AckMessage { dry_run: true, .. }
        | Request::RemoveAccountConfig { dry_run: true, .. }
        | Request::AddAccountAddress { dry_run: true, .. }
        | Request::RemoveAccountAddress { dry_run: true, .. }
        | Request::SetLlmKey { dry_run: true, .. }
        | Request::RemoveLlmKey { dry_run: true, .. }
        | Request::UnsubscribePurge { dry_run: true, .. }
        | Request::ScanDeliveries { dry_run: true, .. }
        | Request::RebuildRelationshipProfiles { dry_run: true, .. }
        | Request::RedactActivity { dry_run: true, .. }
        | Request::PruneActivity { dry_run: true, .. }
        | Request::DismissDeskThreads { dry_run: true, .. }
        | Request::RecordPromise { dry_run: true, .. }
        | Request::SetTodoState { dry_run: true, .. }
        | Request::CorrectTodo { dry_run: true, .. }
        | Request::UndoTodoCorrection { dry_run: true, .. }
        | Request::ScheduleTodo { dry_run: true, .. }
        | Request::UpdateTodo { dry_run: true, .. }
        | Request::CreateTodo { dry_run: true, .. }
        | Request::SetTodoCatchup { dry_run: true, .. }
        | Request::MoveMessage { dry_run: true, .. }
        | Request::SetModeDone { dry_run: true, .. }
        | Request::MergePeople { dry_run: true, .. }
        | Request::SplitPerson { dry_run: true, .. }
        | Request::SetRecordField { dry_run: true, .. }
        | Request::DismissRecord { dry_run: true, .. }
        | Request::FileRecord { dry_run: true, .. }
        | Request::SetRecordSender { dry_run: true, .. }
        | Request::SetReadingLater { dry_run: true, .. }
        | Request::LetGoDigest { dry_run: true, .. }
        | Request::SetUpdateSource { dry_run: true, .. }
        | Request::ResolveDeskItems { dry_run: true, .. }
        | Request::DeferThreads { dry_run: true, .. } => Read,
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
        | Request::ExportRecords {
            attachments_dir: None,
            ..
        }
        | Request::ExportRecords { dry_run: true, .. }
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
        | Request::GetThreadGists {
            generate: false, ..
        }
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
        | Request::GetEventChanges { .. }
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
        | Request::SaveDraftToServer { .. }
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

        Request::GetThreadGists { generate: true, .. }
        | Request::AssistantSend { .. }
        | Request::AssistantDecide { .. }
        | Request::AssistantCancel { .. }
        | Request::ExportRecords {
            attachments_dir: Some(_),
            dry_run: false,
            ..
        }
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
        | Request::SetKeywords { .. }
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
        | Request::DismissImportance { .. }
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
        | Request::ReopenCommitment { .. }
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
    request_is_read_only(req) && !matches!(req, Request::ExportRecords { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_a_turn_or_generating_gists_requires_write_access() {
        for request in [
            Request::AssistantSend {
                conversation_id: None,
                message: "test".into(),
                context: Default::default(),
            },
            Request::AssistantDecide {
                conversation_id: "test".into(),
                decisions: Vec::new(),
            },
            Request::AssistantCancel {
                conversation_id: "test".into(),
            },
            Request::GetThreadGists {
                thread_ids: Vec::new(),
                generate: true,
                automated: false,
            },
        ] {
            assert!(!request_is_read_only(&request));
            assert!(!request_is_abandonable(&request));
            assert!(request_requires_destructive_capability(&request));
        }
        assert!(request_is_read_only(&Request::GetThreadGists {
            thread_ids: Vec::new(),
            generate: false,
            automated: false
        }));
    }

    #[test]
    fn account_removal_preview_requires_no_write_permission() {
        for dry_run in [true, false] {
            let request = Request::RemoveAccountConfig {
                key: "test".into(),
                purge_local_data: true,
                dry_run,
            };
            assert_eq!(request_is_read_only(&request), dry_run);
            assert_eq!(request_requires_destructive_capability(&request), !dry_run);
            assert_eq!(
                super::super::request_destructive_action(&request).is_none(),
                dry_run
            );
        }
    }
}
