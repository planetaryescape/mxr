use mxr_protocol::*;

pub(super) fn request_kind(req: &Request) -> &'static str {
    match req {
        Request::ListEnvelopes { .. } => "list_envelopes",
        Request::ListEnvelopesByIds { .. } => "list_envelopes_by_ids",
        Request::PlanUnsubscribe { .. } => "plan_unsubscribe",
        Request::GetEnvelope { .. } => "get_envelope",
        Request::GetBody { .. } => "get_body",
        Request::GetInvite { .. } => "get_invite",
        Request::ListInvites { .. } => "list_invites",
        Request::ListCalendarEvents { .. } => "list_calendar_events",
        Request::ExportCalendarIcs { .. } => "export_calendar_ics",
        Request::GetCalDavStatus => "get_caldav_status",
        Request::ListCalDavEvents { .. } => "list_caldav_events",
        Request::SetCalDavConnection { .. } => "set_caldav_connection",
        Request::PushCalendarEventCalDav { .. } => "push_calendar_event_caldav",
        Request::DeleteCalendarEventCalDav { .. } => "delete_calendar_event_caldav",
        Request::BackfillCalendarInvites { .. } => "backfill_calendar_invites",
        Request::RespondInvite { .. } => "respond_invite",
        Request::PrepareInviteResponse { .. } => "prepare_invite_response",
        Request::MarkInviteAnswered { .. } => "mark_invite_answered",
        Request::GetHtmlImageAssets { .. } => "get_html_image_assets",
        Request::ReadInlineImage { .. } => "read_inline_image",
        Request::DownloadAttachment { .. } => "download_attachment",
        Request::GetAttachmentTransferMetadata { .. } => "attachment_transfer_metadata",
        Request::ReadAttachmentChunk { .. } => "read_attachment_chunk",
        Request::PreviewDraftAttachment { .. } => "preview_draft_attachment",
        Request::BeginDraftAttachment { .. } => "begin_draft_attachment",
        Request::WriteDraftAttachmentChunk { .. } => "write_draft_attachment_chunk",
        Request::FinalizeDraftAttachment { .. } => "finalize_draft_attachment",
        Request::OpenAttachment { .. } => "open_attachment",
        Request::ListBodies { .. } => "list_bodies",
        Request::GetThread { .. } => "get_thread",
        Request::ListThreads { .. } => "list_threads",
        Request::ListLabels { .. } => "list_labels",
        Request::SystemMailboxCounts { .. } => "system_mailbox_counts",
        Request::ListCategories { .. } => "list_categories",
        Request::ListCategoryMessages { .. } => "list_category_messages",
        Request::GetCategoryMemberships { .. } => "get_category_memberships",
        Request::CreateCategory { .. } => "create_category",
        Request::PreviewCategoryName { .. } => "preview_category_name",
        Request::RenameCategory { .. } => "rename_category",
        Request::PreviewCategoryMembership { .. } => "preview_category_membership",
        Request::ApplyCategoryMembership { .. } => "apply_category_membership",
        Request::PreviewDeleteCategory { .. } => "preview_delete_category",
        Request::DeleteCategory { .. } => "delete_category",
        Request::UndoCategoryMembership { .. } => "undo_category_membership",
        Request::CreateLabel { .. } => "create_label",
        Request::DeleteLabel { .. } => "delete_label",
        Request::RenameLabel { .. } => "rename_label",
        Request::RuleCategories { .. } => "rule_categories",
        Request::ExplainCategoryMembership { .. } => "explain_category_membership",
        Request::RuleTreatment { .. } => "rule_treatment",
        Request::ListRules => "list_rules",
        Request::ListAccounts => "list_accounts",
        Request::ListAccountsConfig => "list_accounts_config",
        Request::AuthorizeAccountConfig { .. } => "authorize_account_config",
        Request::StartAuthSession { .. } => "start_auth_session",
        Request::GetAuthSession { .. } => "get_auth_session",
        Request::CancelAuthSession { .. } => "cancel_auth_session",
        Request::CompleteAuthSession { .. } => "complete_auth_session",
        Request::UpsertAccountConfig { .. } => "upsert_account_config",
        Request::SetAccountIdentity { .. } => "set_account_identity",
        Request::SetDefaultAccount { .. } => "set_default_account",
        Request::TestAccountConfig { .. } => "test_account_config",
        Request::DiscoverAccountSettings { .. } => "discover_account_settings",
        Request::ListCompanionApps => "list_companion_apps",
        Request::InstallCompanionApp { .. } => "install_companion_app",
        Request::DisableAccountConfig { .. } => "disable_account_config",
        Request::RemoveAccountConfig { .. } => "remove_account_config",
        Request::RepairAccountConfig { .. } => "repair_account_config",
        Request::GetRule { .. } => "get_rule",
        Request::GetRuleForm { .. } => "get_rule_form",
        Request::UpsertRule { .. } => "upsert_rule",
        Request::UpsertRuleForm { .. } => "upsert_rule_form",
        Request::DeleteRule { .. } => "delete_rule",
        Request::DryRunRules { .. } => "dry_run_rules",
        Request::ListEvents { .. } => "list_events",
        Request::GetLogs { .. } => "get_logs",
        Request::GetDoctorReport => "get_doctor_report",
        Request::GenerateBugReport { .. } => "generate_bug_report",
        Request::ListRuleHistory { .. } => "list_rule_history",
        Request::Search { .. } => "search",
        Request::SyncNow { .. } => "sync_now",
        Request::PreviewSyncAll => "preview_sync_all",
        Request::SyncAll => "sync_all",
        Request::GetSyncStatus { .. } => "get_sync_status",
        Request::SetFlags { .. } => "set_flags",
        Request::SetKeywords { .. } => "set_keywords",
        Request::Count { .. } => "count",
        Request::SearchAggregation { .. } => "search_aggregation",
        Request::GetHeaders { .. } => "get_headers",
        Request::ListSavedSearches => "list_saved_searches",
        Request::ListSavedSearchUnreadCounts => "list_saved_search_unread_counts",
        Request::ListSubscriptions { .. } => "list_subscriptions",
        Request::ListStorageBreakdown { .. } => "list_storage_breakdown",
        Request::ListLargestMessages { .. } => "list_largest_messages",
        Request::Wrapped { .. } => "wrapped",
        Request::ListStaleThreads { .. } => "list_stale_threads",
        Request::ListContactAsymmetry { .. } => "list_contact_asymmetry",
        Request::ListContactDecay { .. } => "list_contact_decay",
        Request::RefreshContacts => "refresh_contacts",
        Request::RebuildAnalytics => "rebuild_analytics",
        Request::RecomputeLinkCounts => "recompute_link_counts",
        Request::CompactStore { .. } => "compact_store",
        Request::ListResponseTime { .. } => "list_response_time",
        Request::ListAccountAddresses { .. } => "list_account_addresses",
        Request::AddAccountAddress { .. } => "add_account_address",
        Request::RemoveAccountAddress { .. } => "remove_account_address",
        Request::SetPrimaryAccountAddress { .. } => "set_primary_account_address",
        Request::GetLlmStatus => "get_llm_status",
        Request::GetLlmConfig => "get_llm_config",
        Request::UpdateLlmConfig { .. } => "update_llm_config",
        Request::ReloadLlmConfig => "reload_llm_config",
        Request::SetLlmKey { .. } => "set_llm_key",
        Request::RemoveLlmKey { .. } => "remove_llm_key",
        Request::GetNotificationChimes => "get_notification_chimes",
        Request::ResolveTime { .. } => "resolve_time",
        Request::UpdateNotificationChimes { .. } => "update_notification_chimes",
        Request::PatchNotificationChimes { .. } => "patch_notification_chimes",
        Request::PreviewNotificationChime { .. } => "preview_notification_chime",
        Request::GetSemanticStatus => "get_semantic_status",
        Request::EnableSemantic { .. } => "enable_semantic",
        Request::InstallSemanticProfile { .. } => "install_semantic_profile",
        Request::UseSemanticProfile { .. } => "use_semantic_profile",
        Request::ReindexSemantic { .. } => "reindex_semantic",
        Request::BackfillSemantic => "backfill_semantic",
        Request::CreateSavedSearch { .. } => "create_saved_search",
        Request::DeleteSavedSearch { .. } => "delete_saved_search",
        Request::UpdateSavedSearch { .. } => "update_saved_search",
        Request::RunSavedSearch { .. } => "run_saved_search",
        Request::Mutation { mutation: cmd, .. } => mutation_kind(cmd),
        Request::StartMutationJob { mutation: cmd, .. } => mutation_kind(cmd),
        Request::PreviewSelection { .. } => "preview_selection",
        Request::StartSelectionJob { .. } => "start_selection_job",
        Request::GetRecoveryStatus => "recovery_status",
        Request::ActivateRecovery { .. } => "recovery_activate",
        Request::PrepareRecoveredDraft { .. } => "recovery_prepare_draft",
        Request::GetArchiveWorkspace => "archive_workspace",
        Request::PreviewArchive { .. } => "archive_preview",
        Request::SubmitArchive { .. } => "archive_submit",
        Request::GetArchiveOperation { .. } => "archive_outcome",
        Request::ListJobs => "list_jobs",
        Request::GetJob { .. } => "get_job",
        Request::UndoMutation { .. } => "undo_mutation",
        Request::UndoPreview { .. } => "undo_preview",
        Request::Unsubscribe { .. } => "unsubscribe",
        Request::UnsubscribePurge { .. } => "unsubscribe_purge",
        Request::CommitUnsubscribePreview { .. } => "commit_unsubscribe_preview",
        Request::Snooze { .. } => "snooze",
        Request::Unsnooze { .. } => "unsnooze",
        Request::ListSnoozed => "list_snoozed",
        Request::SetReplyLater { .. } => "set_reply_later",
        Request::ListReplyQueue => "list_reply_queue",
        Request::SetAutoReminder { .. } => "set_auto_reminder",
        Request::CancelAutoReminder { .. } => "cancel_auto_reminder",
        Request::ScheduleSend { .. } => "schedule_send",
        Request::CancelScheduledSend { .. } => "cancel_scheduled_send",
        Request::ListScheduledSends { .. } => "list_scheduled_sends",
        Request::ListSnippets => "list_snippets",
        Request::SetSnippet { .. } => "set_snippet",
        Request::DeleteSnippet { .. } => "delete_snippet",
        Request::ListDeliveries { .. } => "list_deliveries",
        Request::GetDelivery { .. } => "get_delivery",
        Request::ResolveDelivery { .. } => "resolve_delivery",
        Request::DismissDelivery { .. } => "dismiss_delivery",
        Request::ReopenDelivery { .. } => "reopen_delivery",
        Request::ScanDeliveries { .. } => "scan_deliveries",
        Request::ListSignatures => "list_signatures",
        Request::ListSignatureDefaults => "list_signature_defaults",
        Request::SetSignature { .. } => "set_signature",
        Request::DeleteSignature { .. } => "delete_signature",
        Request::SetSignatureDefault { .. } => "set_signature_default",
        Request::ClearSignatureDefault { .. } => "clear_signature_default",
        Request::ResolveSignature { .. } => "resolve_signature",
        Request::GetSenderProfile { .. } => "get_sender_profile",
        Request::ListSenders { .. } => "list_senders",
        Request::GetRelationshipProfile { .. } => "get_relationship_profile",
        Request::RebuildRelationshipProfile { .. } => "rebuild_relationship_profile",
        Request::RebuildRelationshipProfiles { .. } => "rebuild_relationship_profiles",
        Request::ListCommitments { .. } => "list_commitments",
        Request::ResolveCommitment { .. } => "resolve_commitment",
        Request::ReopenCommitment { .. } => "reopen_commitment",
        Request::GetUserVoice { .. } => "get_user_voice",
        Request::RebuildUserVoice { .. } => "rebuild_user_voice",
        Request::HumanizerScore { .. } => "humanizer_score",
        Request::HumanizerRewrite { .. } => "humanizer_rewrite",
        Request::ListScreenerQueue { .. } => "list_screener_queue",
        Request::ListScreenerDecisions { .. } => "list_screener_decisions",
        Request::SetScreenerDecision { .. } => "set_screener_decision",
        Request::ClearScreenerDecision { .. } => "clear_screener_decision",
        Request::SummarizeThread { .. } => "summarize_thread",
        Request::TriageSearch { .. } => "triage_search",
        Request::DraftCompose { .. } => "draft_compose",
        Request::DraftRefine { .. } => "draft_refine",
        Request::ComposeAssist { .. } => "compose_assist",
        Request::ApplyComposeProposal { .. } => "apply_compose_proposal",
        Request::DraftEval { .. } => "draft_eval",
        Request::DraftEvalQuick => "draft_eval_quick",
        Request::ClassifyReport { .. } => "classify_report",
        Request::ClassifyCompare { .. } => "classify_compare",
        Request::ClassifyEval { .. } => "classify_eval",
        Request::PrepareReply { .. } => "prepare_reply",
        Request::EnsureReplyDraft { .. } => "ensure_reply_draft",
        Request::SetReplyDraftAudience { .. } => "set_reply_draft_audience",
        Request::PrepareForward { .. } => "prepare_forward",
        Request::SendDraft { .. } => "send_draft",
        Request::SaveDraft { .. } => "save_draft",
        Request::SendStoredDraft { .. } => "send_stored_draft",
        Request::CheckDraftSafety { .. } => "check_draft_safety",
        Request::ResolveSendFrom { .. } => "resolve_send_from",
        Request::ExtractDraftCommitments { .. } => "extract_draft_commitments",
        Request::ListOwedReplies { .. } => "list_owed_replies",
        Request::GetDesk { .. } => "get_desk",
        Request::DismissDeskThreads { .. } => "dismiss_desk_threads",
        Request::RestoreDeskThreads { .. } => "restore_desk_threads",
        Request::ResolveDeskItems { .. } => "resolve_desk_items",
        Request::DeferThreads { .. } => "defer_threads",
        Request::ListPlace { .. } => "list_place",
        Request::GetMessageKind { .. } => "get_message_kind",
        Request::SetSenderKind { .. } => "set_sender_kind",
        Request::PinMessages { .. } => "pin_messages",
        Request::SweepPlace { .. } => "sweep_place",
        Request::ArchiveAsk { .. } => "archive_ask",
        Request::ListDecisionLog { .. } => "list_decision_log",
        Request::GetDecision { .. } => "get_decision",
        Request::RebuildDecisionLog { .. } => "rebuild_decision_log",
        Request::SendTimeRecommendation { .. } => "send_time_recommendation",
        Request::GetThreadBriefing { .. } => "get_thread_briefing",
        Request::GetThreadContext { .. } => "get_thread_context",
        Request::GetThreadPreviews { .. } => "get_thread_previews",
        Request::GetThreadGist { .. } => "get_thread_gist",
        Request::GetThreadGists { .. } => "get_thread_gists",
        Request::DetectPromises { .. } => "detect_promises",
        Request::RecordPromise { .. } => "record_promise",
        Request::GetTodoRunway { .. } => "get_todo_runway",
        Request::GetMicrosoftTodoStatus => "get_microsoft_todo_status",
        Request::SendTodoToMicrosoft { .. } => "send_todo_to_microsoft",
        Request::SyncMicrosoftTodos { .. } => "sync_microsoft_todos",
        Request::ListTodos { .. } => "list_todos",
        Request::GetTodo { .. } => "get_todo",
        Request::GetTodoPaymentDetails { .. } => "get_todo_payment_details",
        Request::SetTodoState { .. } => "set_todo_state",
        Request::CorrectTodo { .. } => "correct_todo",
        Request::UndoTodoCorrection { .. } => "undo_todo_correction",
        Request::ResolveTodoSuggestion { .. } => "resolve_todo_suggestion",
        Request::GetNow { .. } => "get_now",
        Request::GetArrivals { .. } => "get_arrivals",
        Request::ListArrivals { .. } => "list_arrivals",
        Request::GetArrivalModes { .. } => "get_arrival_modes",
        Request::MoveMessage { .. } => "move_message",
        Request::UndoMove { .. } => "undo_move",
        Request::ListCorrections { .. } => "list_corrections",
        Request::GetRail { .. } => "get_rail",
        Request::GetFreshness { .. } => "get_freshness",
        Request::GetModeMembership { .. } => "get_mode_membership",
        Request::ListMessages { .. } => "list_messages",
        Request::GetPerson { .. } => "get_person",
        Request::AckMessage { .. } => "ack_message",
        Request::MergePeople { .. } => "merge_people",
        Request::SplitPerson { .. } => "split_person",
        Request::ListMergeSuggestions { .. } => "list_merge_suggestions",
        Request::SetModeDone { .. } => "set_mode_done",
        Request::DismissImportance { .. } => "dismiss_importance",
        Request::GetReadingEdition { .. } => "get_reading_edition",
        Request::GetReadingItem { .. } => "get_reading_item",
        Request::SetReadingLater { .. } => "set_reading_later",
        Request::RecordReadingEngagement { .. } => "record_reading_engagement",
        Request::FetchArticle { .. } => "fetch_article",
        Request::SaveHighlight { .. } => "save_highlight",
        Request::UpdateHighlight { .. } => "update_highlight",
        Request::RemoveHighlight { .. } => "remove_highlight",
        Request::ExportReadingHighlights { .. } => "export_reading_highlights",
        Request::SetReadingSource { .. } => "set_reading_source",
        Request::GetMarginaliaStatus => "get_marginalia_status",
        Request::SetMarginaliaConnection { .. } => "set_marginalia_connection",
        Request::SendReadingToMarginalia { .. } => "send_reading_to_marginalia",
        Request::SyncMarginaliaHighlights { .. } => "sync_marginalia_highlights",
        Request::GetAssistantAvailability => "get_assistant_availability",
        Request::GetAssistantModels => "get_assistant_models",
        Request::GetComposeModels => "get_compose_models",
        Request::SetAssistantModel { .. } => "set_assistant_model",
        Request::AssistantSend { .. } => "assistant_send",
        Request::AssistantDecide { .. } => "assistant_decide",
        Request::AssistantCancel { .. } => "assistant_cancel",
        Request::SetAssistantAutoApprove { .. } => "set_assistant_auto_approve",
        Request::ListAssistantConversations { .. } => "list_assistant_conversations",
        Request::GetAssistantConversation { .. } => "get_assistant_conversation",
        Request::GetAssistantStepRows { .. } => "get_assistant_step_rows",
        Request::DeleteAssistantConversation { .. } => "delete_assistant_conversation",
        Request::ListOneTimeCodes { .. } => "list_one_time_codes",
        Request::GetUpdatesDigest { .. } => "get_updates_digest",
        Request::LetGoDigest { .. } => "let_go_digest",
        Request::SetUpdateSource { .. } => "set_update_source",
        Request::ScheduleTodo { .. } => "schedule_todo",
        Request::UpdateTodo { .. } => "update_todo",
        Request::CreateTodo { .. } => "create_todo",
        Request::GetTodoCatchup { .. } => "get_todo_catchup",
        Request::SetTodoCatchup { .. } => "set_todo_catchup",
        Request::GetKeymap => "get_keymap",
        Request::UpdateKeys { .. } => "update_keys",
        Request::GetModeGuide { .. } => "get_mode_guide",
        Request::SetHintSeen { .. } => "set_hint_seen",
        Request::SetModeRowSeen { .. } => "set_mode_row_seen",
        Request::ListRecords { .. } => "list_records",
        Request::ListRecordSubscriptions { .. } => "list_record_subscriptions",
        Request::GetRecord { .. } => "get_record",
        Request::AnswerFromRecords { .. } => "answer_from_records",
        Request::SetRecordField { .. } => "set_record_field",
        Request::DismissRecord { .. } => "dismiss_record",
        Request::FileRecord { .. } => "file_record",
        Request::SetRecordSender { .. } => "set_record_sender",
        Request::ExportRecords { .. } => "export_records",
        Request::GetRecipientBriefing { .. } => "get_recipient_briefing",
        Request::SuggestCollaborators { .. } => "suggest_collaborators",
        Request::FindExpert { .. } => "find_expert",
        Request::ExplainEntity { .. } => "explain_entity",
        Request::WatchCadence { .. } => "watch_cadence",
        Request::UnwatchCadence { .. } => "unwatch_cadence",
        Request::ListCadenceWatch { .. } => "list_cadence_watch",
        Request::ListCadenceDrift { .. } => "list_cadence_drift",
        Request::DeleteDraft { .. } => "delete_draft",
        Request::GetSendOutcome { .. } => "get_send_outcome",
        Request::RecoverSendOutcome { .. } => "recover_send_outcome",
        Request::GetDraft { .. } => "get_draft",
        Request::UpdateDraft { .. } => "update_draft",
        Request::SaveDraftToServer { .. } => "save_draft_to_server",
        Request::ListDrafts => "list_drafts",
        Request::ListDraftSyncStatuses { .. } => "list_draft_sync_statuses",
        Request::GetDraftSyncStatus { .. } => "get_draft_sync_status",
        Request::RetryDraftSync { .. } => "retry_draft_sync",
        Request::ResolveDraftConflict { .. } => "resolve_draft_conflict",
        Request::ListOrphanedDrafts => "list_orphaned_drafts",
        Request::ResetOrphanedDraft { .. } => "reset_orphaned_draft",
        Request::ExportThread { .. } => "export_thread",
        Request::ExportSearch { .. } => "export_search",
        Request::GetStatus => "get_status",
        Request::GetDaemonIdentity => "get_daemon_identity",
        Request::GetEventChanges { .. } => "get_event_changes",
        Request::Ping => "ping",
        Request::Shutdown => "shutdown",
        Request::RemoteRead { .. } => "remote_read",
        Request::GetRemoteReady => "remote_ready",
        Request::PreviewDraft { .. } => "preview_draft",
        Request::RemoteAuthority { .. } => "remote_authority",
        Request::DeclareClient { .. } => "declare_client",
        Request::RestrictToLocalReads => "restrict_to_local_reads",
        Request::Authenticate { .. } => "authenticate",
        Request::ListEventCategories => "list_event_categories",
        Request::CountEvents { .. } => "count_events",
        Request::ListActivity { .. } => "list_activity",
        Request::CountActivity { .. } => "count_activity",
        Request::ActivityStats { .. } => "activity_stats",
        Request::ExportActivity { .. } => "export_activity",
        Request::RedactActivity { .. } => "redact_activity",
        Request::PruneActivity { .. } => "prune_activity",
        Request::PauseActivity { .. } => "pause_activity",
        Request::ResumeActivity => "resume_activity",
        Request::ListSavedActivityFilters => "list_saved_activity_filters",
        Request::GetSavedActivityFilter { .. } => "get_saved_activity_filter",
        Request::UpsertSavedActivityFilter { .. } => "upsert_saved_activity_filter",
        Request::DeleteSavedActivityFilter { .. } => "delete_saved_activity_filter",
    }
}

fn mutation_kind(cmd: &MutationCommand) -> &'static str {
    match cmd {
        MutationCommand::Archive { .. } => "mutation.archive",
        MutationCommand::ReadAndArchive { .. } => "mutation.read_and_archive",
        MutationCommand::Trash { .. } => "mutation.trash",
        MutationCommand::Spam { .. } => "mutation.spam",
        MutationCommand::Star { .. } => "mutation.star",
        MutationCommand::SetRead { .. } => "mutation.set_read",
        MutationCommand::ModifyLabels { .. } => "mutation.modify_labels",
        MutationCommand::Move { .. } => "mutation.move",
        MutationCommand::Route { .. } => "mutation.route",
    }
}

pub(super) fn request_account_id(req: &Request) -> Option<&mxr_core::AccountId> {
    match req {
        Request::ListEnvelopes { account_id, .. }
        | Request::ListCategories { account_id, .. }
        | Request::ListCategoryMessages { account_id, .. }
        | Request::GetCategoryMemberships { account_id, .. }
        | Request::PreviewCategoryMembership { account_id, .. }
        | Request::UpsertRuleForm { account_id, .. }
        | Request::CreateSavedSearch { account_id, .. }
        | Request::RunSavedSearch { account_id, .. }
        | Request::UnsubscribePurge { account_id, .. }
        | Request::CommitUnsubscribePreview { account_id, .. }
        | Request::TriageSearch { account_id, .. }
        | Request::ExportSearch { account_id, .. }
        | Request::SendTodoToMicrosoft { account_id, .. }
        | Request::SyncMicrosoftTodos { account_id, .. }
        | Request::ListRecords { account_id, .. }
        | Request::AnswerFromRecords { account_id, .. }
        | Request::ExportRecords { account_id, .. }
        | Request::ListThreads { account_id, .. }
        | Request::ListLabels { account_id, .. }
        | Request::SystemMailboxCounts { account_id }
        | Request::DeleteLabel { account_id, .. }
        | Request::CreateLabel { account_id, .. }
        | Request::RenameLabel { account_id, .. }
        | Request::Search { account_id, .. }
        | Request::Count { account_id, .. }
        | Request::SearchAggregation { account_id, .. }
        | Request::ListSubscriptions { account_id, .. }
        | Request::GetDesk { account_id, .. }
        | Request::ListPlace { account_id, .. }
        | Request::SweepPlace { account_id, .. }
        | Request::ListInvites { account_id, .. }
        | Request::ListCalendarEvents { account_id, .. }
        | Request::BackfillCalendarInvites { account_id }
        | Request::ListDeliveries { account_id, .. }
        | Request::ScanDeliveries { account_id, .. }
        | Request::RebuildRelationshipProfiles { account_id, .. }
        | Request::GetTodoRunway { account_id, .. }
        | Request::ListTodos { account_id, .. }
        | Request::ListRecordSubscriptions { account_id }
        | Request::GetTodoCatchup { account_id }
        | Request::GetNow { account_id }
        | Request::GetArrivals { account_id, .. }
        | Request::ListArrivals { account_id, .. }
        | Request::ListCorrections { account_id, .. }
        | Request::GetRail { account_id }
        | Request::GetFreshness { account_id, .. }
        | Request::ListMessages { account_id, .. }
        | Request::GetPerson { account_id, .. }
        | Request::ListMergeSuggestions { account_id }
        | Request::GetReadingEdition { account_id, .. }
        | Request::ExportReadingHighlights { account_id }
        | Request::ListOneTimeCodes { account_id, .. }
        | Request::GetUpdatesDigest { account_id, .. }
        | Request::LetGoDigest { account_id, .. }
        | Request::SetUpdateSource { account_id, .. }
        | Request::SetTodoCatchup { account_id, .. }
        | Request::ListSenders { account_id, .. }
        | Request::ListStorageBreakdown { account_id, .. }
        | Request::ListLargestMessages { account_id, .. }
        | Request::Wrapped { account_id, .. }
        | Request::ListStaleThreads { account_id, .. }
        | Request::ListContactAsymmetry { account_id, .. }
        | Request::ListContactDecay { account_id, .. }
        | Request::ListResponseTime { account_id, .. }
        | Request::SyncNow { account_id, .. }
        | Request::ListScheduledSends { account_id } => account_id.as_ref(),
        Request::ListAccountAddresses { account_id }
        | Request::WriteDraftAttachmentChunk { account_id, .. }
        | Request::FinalizeDraftAttachment { account_id, .. }
        | Request::GetSenderProfile { account_id, .. }
        | Request::ListScreenerQueue { account_id, .. }
        | Request::ListScreenerDecisions { account_id, .. }
        | Request::SetScreenerDecision { account_id, .. }
        | Request::ClearScreenerDecision { account_id, .. }
        | Request::GetSendOutcome { account_id, .. }
        | Request::RecoverSendOutcome { account_id, .. }
        | Request::AddAccountAddress { account_id, .. }
        | Request::RemoveAccountAddress { account_id, .. }
        | Request::SetPrimaryAccountAddress { account_id, .. }
        | Request::GetRelationshipProfile { account_id, .. }
        | Request::RebuildRelationshipProfile { account_id, .. }
        | Request::ListCommitments { account_id, .. }
        | Request::ListOwedReplies { account_id, .. }
        | Request::ListDecisionLog { account_id, .. }
        | Request::RebuildDecisionLog { account_id, .. }
        | Request::SendTimeRecommendation { account_id, .. }
        | Request::FindExpert { account_id, .. }
        | Request::ExplainEntity { account_id, .. }
        | Request::WatchCadence { account_id, .. }
        | Request::UnwatchCadence { account_id, .. }
        | Request::ListCadenceWatch { account_id }
        | Request::ListCadenceDrift { account_id }
        | Request::GetRecipientBriefing { account_id, .. }
        | Request::GetUserVoice { account_id }
        | Request::RebuildUserVoice { account_id }
        | Request::SetSenderKind { account_id, .. }
        | Request::MergePeople { account_id, .. }
        | Request::SplitPerson { account_id, .. }
        | Request::SetReadingSource { account_id, .. } => Some(account_id),
        Request::SetModeRowSeen { account_id, .. } => Some(account_id),
        Request::PreviewSelection {
            selection: mxr_protocol::SelectionData::Search { account_id, .. },
            ..
        }
        | Request::StartSelectionJob {
            selection: mxr_protocol::SelectionData::Search { account_id, .. },
            ..
        } => account_id.as_ref(),
        Request::DraftCompose { account_id, .. } => account_id.as_ref(),
        Request::ComposeAssist {
            draft: mxr_protocol::DraftTargetData::New { account_id, .. },
            ..
        } => Some(account_id),
        Request::DraftEval { account_id, .. } => account_id.as_ref(),
        Request::ClassifyReport { account_id, .. }
        | Request::ClassifyCompare { account_id, .. }
        | Request::ClassifyEval { account_id, .. } => account_id.as_ref(),
        Request::SetSignatureDefault { account_id, .. }
        | Request::ClearSignatureDefault { account_id, .. }
        | Request::ResolveSignature { account_id, .. } => account_id.as_ref(),
        Request::GetSyncStatus { account_id } => Some(account_id),
        Request::ResolveSendFrom { account_id, .. } => Some(account_id),
        Request::PreviewDraftAttachment { metadata }
        | Request::BeginDraftAttachment { metadata } => Some(&metadata.account_id),
        Request::SendDraft { draft, .. }
        | Request::SaveDraft { draft }
        | Request::UpdateDraft { draft }
        | Request::SaveDraftToServer { draft }
        | Request::PreviewDraft { draft, .. }
        | Request::CheckDraftSafety { draft, .. }
        | Request::ExtractDraftCommitments { draft }
        | Request::SuggestCollaborators { draft, .. } => Some(&draft.account_id),
        Request::DetectPromises {
            source: PromiseSourceData::Draft { draft },
            ..
        } => Some(&draft.account_id),
        Request::SendStoredDraft { .. }
        | Request::DeleteDraft { .. }
        | Request::GetDraftSyncStatus { .. }
        | Request::RetryDraftSync { .. }
        | Request::ResolveDraftConflict { .. } => None,
        Request::ListDraftSyncStatuses { account_id } => account_id.as_ref(),
        Request::ArchiveAsk { filters, .. } => filters.account_id.as_ref(),
        _ => None,
    }
}

pub(super) fn request_account_key(req: &Request) -> Option<&str> {
    match req {
        Request::AuthorizeAccountConfig { account, .. }
        | Request::StartAuthSession { account, .. }
        | Request::UpsertAccountConfig { account }
        | Request::TestAccountConfig { account } => Some(account.key.as_str()),
        Request::SetAccountIdentity { key, .. } => Some(key.as_str()),
        Request::SetDefaultAccount { key } => Some(key.as_str()),
        Request::DisableAccountConfig { key } => Some(key.as_str()),
        Request::RemoveAccountConfig { key, .. } => Some(key.as_str()),
        Request::RepairAccountConfig { account } => Some(account.key.as_str()),
        _ => None,
    }
}
