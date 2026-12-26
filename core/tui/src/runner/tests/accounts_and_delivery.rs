use super::*;
use crate::app::AccountFormMode;
use mxr_sdk::types::{
    AccountDiscoveryData, AccountDiscoverySourceData, DiscoveredProviderData, DiscoveredServerData,
    TlsMode,
};
use mxr_sdk::{ops, Command, Error, Reply};

#[test]
fn send_key_is_ignored_for_unchanged_draft_confirmation() {
    let mut app = App::new();
    app.compose.pending_send_confirm = Some(PendingSend {
        draft_revision: None,
        account_id: AccountId::new(),
        fm: mxr_compose::frontmatter::ComposeFrontmatter {
            to: "a@example.com".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Hello".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: vec![],
            thread_id: None,
            attach: vec![],
            signature: None,
            forward_source: None,
        },
        body: "Body".into(),
        draft_path: std::path::PathBuf::from("/tmp/draft.md"),
        intent: mxr_core::DraftIntent::New,
        mode: PendingSendMode::Unchanged,
        safety_report: None,
        safety_check_failed: None,
        override_token: None,
        suggested_collaborators: vec![],
        invite_reply: None,
        resolved_from: None,
        stored_draft: None,
    });

    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));

    assert_eq!(
        app.compose
            .pending_send_confirm
            .as_ref()
            .map(|pending| pending.mode),
        Some(PendingSendMode::Unchanged)
    );
    assert!(app.pending_mutation_queue.is_empty());
}

#[test]
fn send_key_uses_pending_compose_account() {
    let mut app = App::new();
    let pending_account_id = AccountId::new();
    let other_account_id = AccountId::new();
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.envelopes[0].account_id = other_account_id;
    app.compose.pending_send_confirm = Some(PendingSend {
        draft_revision: None,
        account_id: pending_account_id.clone(),
        fm: mxr_compose::frontmatter::ComposeFrontmatter {
            to: "a@example.com".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Hello".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: vec![],
            thread_id: None,
            attach: vec![],
            signature: None,
            forward_source: None,
        },
        body: "Body".into(),
        draft_path: std::path::PathBuf::from("/tmp/draft.md"),
        intent: mxr_core::DraftIntent::New,
        mode: PendingSendMode::SendOrSave,
        safety_report: None,
        safety_check_failed: None,
        override_token: None,
        suggested_collaborators: vec![],
        invite_reply: None,
        resolved_from: None,
        stored_draft: None,
    });

    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));

    match app
        .pending_mutation_queue
        .first()
        .map(|queued| &queued.request)
    {
        Some(Command::SendDraft(ops::SendDraft { draft, .. })) => {
            assert_eq!(draft.account_id, pending_account_id);
        }
        other => panic!("Expected SendDraft request, got {other:?}"),
    }
}

#[test]
fn send_at_prompt_saves_draft_then_schedules_send() {
    let mut app = App::new();
    let pending_account_id = AccountId::new();
    app.compose.pending_send_confirm = Some(PendingSend {
        draft_revision: None,
        account_id: pending_account_id.clone(),
        fm: mxr_compose::frontmatter::ComposeFrontmatter {
            to: "a@example.com".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Scheduled hello".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: vec![],
            thread_id: None,
            attach: vec![],
            signature: None,
            forward_source: None,
        },
        body: "Body".into(),
        draft_path: std::path::PathBuf::from("/tmp/scheduled-draft.md"),
        intent: mxr_core::DraftIntent::New,
        mode: PendingSendMode::SendOrSave,
        safety_report: None,
        safety_check_failed: None,
        override_token: None,
        suggested_collaborators: vec![],
        invite_reply: None,
        resolved_from: None,
        stored_draft: None,
    });

    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    for c in "in 2h".chars() {
        let _ = app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    let _ = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert!(app.compose.pending_send_confirm.is_none());
    assert!(app.compose.pending_send_at_input.is_none());
    let queue = app.take_pending_platform_dispatch();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].prelude.len(), 1);
    let draft_id = match &queue[0].prelude[0] {
        Command::SaveDraft(ops::SaveDraft { draft }) => {
            assert_eq!(draft.account_id, pending_account_id);
            assert_eq!(draft.subject, "Scheduled hello");
            assert_eq!(
                draft.id,
                DraftId::from_provider_id("compose-file", "/tmp/scheduled-draft.md")
            );
            draft.id.clone()
        }
        other => panic!("Expected SaveDraft prelude, got {other:?}"),
    };
    match &queue[0].request {
        Command::ScheduleSend(ops::ScheduleSend {
            managed_attachments_reviewed: true,
            draft_id: scheduled_id,
            send_at,
            ..
        }) => {
            assert_eq!(scheduled_id, &draft_id);
            assert!(*send_at > chrono::Utc::now());
        }
        other => panic!("Expected ScheduleSend request, got {other:?}"),
    }
}

fn test_draft(subject: &str) -> Draft {
    let now = chrono::Utc::now();
    Draft {
        revision: Some(1),
        id: DraftId::new(),
        account_id: AccountId::new(),
        from: None,
        reply_headers: None,
        intent: DraftIntent::New,
        to: vec![Address {
            name: None,
            email: "alice@example.com".into(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: subject.into(),
        content: DraftContent::markdown("Body."),
        managed_attachments: None,
        attachments: vec![],
        inline_assets: vec![],
        inline_calendar_reply: None,
        created_at: now,
        updated_at: now,
    }
}

fn test_draft_account(
    account_id: AccountId,
    supports_server_drafts: bool,
) -> mxr_sdk::types::AccountSummaryData {
    let capabilities = mxr_sdk::types::AccountCapabilitiesData {
        supports_server_drafts,
        ..Default::default()
    };
    mxr_sdk::types::AccountSummaryData {
        identity: None,
        account_id,
        key: Some("work".into()),
        name: "Work".into(),
        email: "me@example.com".into(),
        provider_kind: "gmail".into(),
        sync_kind: Some("gmail".into()),
        send_kind: Some("gmail".into()),
        enabled: true,
        is_default: true,
        source: mxr_sdk::types::AccountSourceData::Runtime,
        editable: mxr_sdk::types::AccountEditModeData::RuntimeOnly,
        sync: None,
        send: None,
        capabilities,
    }
}

#[test]
fn stored_drafts_delete_previews_then_commits_the_captured_draft() {
    let mut app = App::new();
    let drafts = vec![test_draft("First"), test_draft("Second")];
    let first_id = drafts[0].id.clone();
    app.modals.drafts.open_loading();
    app.modals.drafts.set_drafts(drafts);

    let action = app.handle_key(KeyEvent::new(KeyCode::Char('#'), KeyModifiers::SHIFT));
    assert_eq!(action, Some(Action::StoredDraftsModalPreviewDelete));
    app.apply(action.unwrap());
    assert!(app.pending_draft_operation.is_none());

    app.modals.drafts.selected_index = 1;
    let action = app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
    assert_eq!(action, Some(Action::StoredDraftsModalConfirm));
    app.apply(action.unwrap());

    assert!(matches!(
        app.pending_draft_operation,
        Some(crate::app::StoredDraftOperation::Delete { ref draft }) if draft.id == first_id
    ));
}

#[test]
fn the_draft_delete_confirm_opens_on_keep_so_a_bare_enter_deletes_nothing() {
    let open = || {
        let mut app = App::new();
        app.modals.drafts.open_loading();
        app.modals.drafts.set_drafts(vec![test_draft("First")]);
        let action = app.handle_key(KeyEvent::new(KeyCode::Char('#'), KeyModifiers::SHIFT));
        app.apply(action.expect("# previews the delete"));
        app
    };
    let mut app = open();
    let action = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(action, Some(Action::StoredDraftsModalCancelConfirmation));
    app.apply(action.unwrap());
    assert!(app.pending_draft_operation.is_none());

    let mut app = open();
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)),
        None
    );
    let action = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(action, Some(Action::StoredDraftsModalConfirm));
    app.apply(action.unwrap());
    assert!(matches!(
        app.pending_draft_operation,
        Some(crate::app::StoredDraftOperation::Delete { .. })
    ));
}

#[test]
fn stored_drafts_provider_copy_previews_then_queues_same_draft() {
    let mut app = App::new();
    let draft = test_draft("Copy me");
    let draft_id = draft.id.clone();
    app.accounts.page.accounts = vec![test_draft_account(draft.account_id.clone(), true)];
    app.modals.drafts.open_loading();
    app.modals.drafts.set_drafts(vec![draft]);

    app.apply(Action::StoredDraftsModalPreviewPush);
    assert!(matches!(
        app.modals.drafts.confirmation,
        Some(crate::app::StoredDraftOperation::Push { ref draft, ref provider })
            if draft.id == draft_id && provider == "gmail"
    ));

    app.apply(Action::StoredDraftsModalConfirm);
    assert!(matches!(
        app.pending_draft_operation,
        Some(crate::app::StoredDraftOperation::Push { ref draft, ref provider })
            if draft.id == draft_id && provider == "gmail"
    ));
}

#[test]
fn send_key_is_ignored_for_missing_recipient_draft_confirmation() {
    let mut app = App::new();
    app.compose.pending_send_confirm = Some(PendingSend {
        draft_revision: None,
        account_id: AccountId::new(),
        fm: mxr_compose::frontmatter::ComposeFrontmatter {
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Hello".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: vec![],
            thread_id: None,
            attach: vec![],
            signature: None,
            forward_source: None,
        },
        body: "Body".into(),
        draft_path: std::path::PathBuf::from("/tmp/draft.md"),
        intent: mxr_core::DraftIntent::New,
        mode: PendingSendMode::DraftOnlyNoRecipients,
        safety_report: None,
        safety_check_failed: None,
        override_token: None,
        suggested_collaborators: vec![],
        invite_reply: None,
        resolved_from: None,
        stored_draft: None,
    });

    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));

    assert_eq!(
        app.compose
            .pending_send_confirm
            .as_ref()
            .map(|pending| pending.mode),
        Some(PendingSendMode::DraftOnlyNoRecipients)
    );
    assert!(app.pending_mutation_queue.is_empty());
}

fn missing_recipient_confirm(draft_path: std::path::PathBuf, account_id: AccountId) -> PendingSend {
    PendingSend {
        draft_revision: None,
        account_id,
        fm: mxr_compose::frontmatter::ComposeFrontmatter {
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Hello".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: vec![],
            thread_id: None,
            attach: vec![],
            signature: None,
            forward_source: None,
        },
        body: "Body".into(),
        draft_path,
        intent: mxr_core::DraftIntent::New,
        mode: PendingSendMode::DraftOnlyNoRecipients,
        safety_report: None,
        safety_check_failed: None,
        override_token: None,
        suggested_collaborators: vec![],
        invite_reply: None,
        resolved_from: None,
        stored_draft: None,
    }
}

#[test]
fn escape_returns_to_the_draft_and_only_hash_discards_it() {
    let temp = std::env::temp_dir().join(format!(
        "mxr-compose-discard-draft-{}-{}.md",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    std::fs::write(&temp, "draft").unwrap();

    let mut app = App::new();
    let account_id = AccountId::new();
    app.compose.pending_send_confirm =
        Some(missing_recipient_confirm(temp.clone(), account_id.clone()));

    let _ = app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    assert!(app.compose.pending_send_confirm.is_none());
    assert!(temp.exists());
    assert!(app.compose.pending_draft_cleanup.is_empty());
    assert_eq!(
        app.compose.pending_compose,
        Some(crate::app::ComposeAction::EditDraft {
            path: temp.clone(),
            account_id: account_id.clone(),
        })
    );

    app.compose.pending_compose = None;
    app.compose.pending_send_confirm = Some(missing_recipient_confirm(temp.clone(), account_id));
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('#'), KeyModifiers::SHIFT));

    assert!(app.compose.pending_send_confirm.is_none());
    assert!(app.compose.pending_compose.is_none());
    assert_eq!(app.compose.pending_draft_cleanup, vec![temp.clone()]);
    assert_eq!(app.status_message.as_deref(), Some("Discarded"));

    let _ = std::fs::remove_file(temp);
}

#[test]
fn diagnostics_recovery_keys_preview_and_confirm_the_same_workspace_owner() {
    let mut app = App::new();
    app.screen = Screen::Diagnostics;
    let paused_status = mxr_core::RecoveryStatusData {
        workspace_id: "workspace-a".into(),
        recovery_generation: "generation-2".into(),
        restore_pending: true,
        source_owner_stopped: false,
        retired_intentions: 1,
        retained_intentions: vec![],
        held_drafts: vec![],
    };
    app.diagnostics.page.recovery = Some(paused_status.clone());

    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)),
        Some(Action::PreviewRecoveryActivation)
    );
    app.apply(Action::PreviewRecoveryActivation);
    let Some((
        Command::ActivateRecovery(ops::ActivateRecovery {
            expected_workspace,
            dry_run: true,
            ..
        }),
        owner,
    )) = app.diagnostics.pending_recovery_request.take()
    else {
        panic!("activation preview must use the owner shown by status");
    };
    assert_eq!(expected_workspace, owner);
    app.apply_recovery_preview_result(
        owner.clone(),
        Command::ActivateRecovery(ops::ActivateRecovery {
            expected_workspace: owner.clone(),
            source_owner_stopped: true,
            dry_run: true,
        }),
        mxr_core::RecoveryActionData {
            status: paused_status,
            prepared_draft: None,
            dry_run: true,
        },
    );
    assert!(matches!(
        app.diagnostics.page.recovery_preview.as_ref(),
        Some(crate::app::RecoveryPreview::Activation { owner: preview_owner })
            if preview_owner.workspace_id == owner.workspace_id
                && preview_owner.recovery_generation == owner.recovery_generation
    ));

    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE)),
        Some(Action::ConfirmRecoveryActivation)
    );
    app.apply(Action::ConfirmRecoveryActivation);
    let Some((
        Command::ActivateRecovery(ops::ActivateRecovery {
            expected_workspace,
            source_owner_stopped: true,
            dry_run: false,
        }),
        confirm_owner,
    )) = app.diagnostics.pending_recovery_request.take()
    else {
        panic!("activation confirmation must explicitly acknowledge the stopped source owner");
    };
    assert_eq!(expected_workspace, owner);
    assert_eq!(confirm_owner, owner);

    let draft_id = DraftId::new();
    let account_id = AccountId::new();
    let activated_status = mxr_core::RecoveryStatusData {
        workspace_id: owner.workspace_id.clone(),
        recovery_generation: owner.recovery_generation.clone(),
        restore_pending: false,
        source_owner_stopped: true,
        retired_intentions: 1,
        retained_intentions: vec![],
        held_drafts: vec![mxr_core::RecoveredDraftData {
            draft_id: draft_id.clone(),
            account_id: account_id.clone(),
            revision: 7,
            subject: "Reviewed subject".into(),
            prepared_draft_id: None,
        }],
    };
    app.diagnostics.page.recovery_preview = None;
    app.apply_recovery_status_snapshot(Some(activated_status.clone()));
    let now = chrono::Utc::now();
    let prepared_draft = mxr_core::Draft {
        revision: Some(1),
        id: DraftId::new(),
        account_id,
        from: None,
        reply_headers: None,
        intent: mxr_core::DraftIntent::New,
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: "Reviewed subject".into(),
        content: mxr_core::DraftContent::markdown("Reviewed body"),
        attachments: vec![],
        managed_attachments: None,
        inline_assets: vec![],
        created_at: now,
        updated_at: now,
        inline_calendar_reply: None,
    };
    app.apply_recovery_preview_result(
        owner.clone(),
        Command::PrepareRecoveredDraft(ops::PrepareRecoveredDraft {
            draft_id: draft_id.clone(),
            expected_revision: 7,
            expected_workspace: owner.clone(),
            dry_run: true,
        }),
        mxr_core::RecoveryActionData {
            status: activated_status,
            prepared_draft: Some(prepared_draft),
            dry_run: true,
        },
    );
    let Some(crate::app::RecoveryPreview::Draft {
        owner: preview_owner,
        draft_id: preview_draft_id,
        revision,
        prepared_draft,
    }) = app.diagnostics.page.recovery_preview.as_ref()
    else {
        panic!("valid draft preview should remain available for confirmation");
    };
    assert_eq!(preview_owner.workspace_id, owner.workspace_id);
    assert_eq!(preview_owner.recovery_generation, owner.recovery_generation);
    assert_eq!(preview_draft_id, &draft_id);
    assert_eq!(*revision, 7);
    assert_eq!(prepared_draft.subject, "Reviewed subject");
    assert_eq!(
        prepared_draft.content.markdown_source(),
        Some("Reviewed body")
    );

    app.apply(Action::ConfirmRecoveredDraft);
    let Some((
        Command::PrepareRecoveredDraft(ops::PrepareRecoveredDraft {
            draft_id: confirmed_draft_id,
            expected_revision,
            expected_workspace,
            dry_run: false,
        }),
        confirmed_owner,
    )) = app.diagnostics.pending_recovery_request.take()
    else {
        panic!("valid prepared-draft preview should confirm through the action path");
    };
    assert_eq!(confirmed_draft_id, draft_id);
    assert_eq!(expected_revision, 7);
    assert_eq!(expected_workspace.workspace_id, owner.workspace_id);
    assert_eq!(
        expected_workspace.recovery_generation,
        owner.recovery_generation
    );
    assert_eq!(confirmed_owner.workspace_id, owner.workspace_id);
    assert_eq!(
        confirmed_owner.recovery_generation,
        owner.recovery_generation
    );
}

#[test]
fn diagnostics_refuses_draft_confirmation_after_original_revision_changes() {
    let mut app = App::new();
    app.screen = Screen::Diagnostics;
    let owner = mxr_sdk::types::ArchiveWorkspaceData {
        workspace_id: "workspace-a".into(),
        recovery_generation: "generation-2".into(),
    };
    let draft_id = DraftId::new();
    let account_id = AccountId::new();
    app.diagnostics.page.recovery = Some(mxr_core::RecoveryStatusData {
        workspace_id: owner.workspace_id.clone(),
        recovery_generation: owner.recovery_generation.clone(),
        restore_pending: false,
        source_owner_stopped: true,
        retired_intentions: 1,
        retained_intentions: vec![],
        held_drafts: vec![mxr_core::RecoveredDraftData {
            draft_id: draft_id.clone(),
            account_id: account_id.clone(),
            revision: 8,
            subject: "Reviewed subject".into(),
            prepared_draft_id: None,
        }],
    });
    let now = chrono::Utc::now();
    app.diagnostics.page.recovery_preview = Some(crate::app::RecoveryPreview::Draft {
        owner,
        draft_id,
        revision: 7,
        prepared_draft: Box::new(mxr_core::Draft {
            revision: Some(1),
            id: DraftId::new(),
            account_id,
            from: None,
            reply_headers: None,
            intent: mxr_core::DraftIntent::New,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: "Reviewed subject".into(),
            content: mxr_core::DraftContent::markdown("Reviewed body"),
            attachments: vec![],
            managed_attachments: None,
            inline_assets: vec![],
            created_at: now,
            updated_at: now,
            inline_calendar_reply: None,
        }),
    });

    app.apply(Action::ConfirmRecoveredDraft);

    assert!(app.diagnostics.pending_recovery_request.is_none());
    assert!(app
        .status_message
        .as_deref()
        .unwrap_or_default()
        .contains("revision changed"));
}

#[test]
fn bulk_archive_requires_confirmation_before_queueing() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(3);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.mailbox.selected_set = app
        .mailbox
        .envelopes
        .iter()
        .map(|env| env.id.clone())
        .collect();

    app.apply(Action::Archive);

    assert!(app.pending_mutation_queue.is_empty());
    match app.modals.pending_bulk_confirm.as_ref() {
        Some(confirm) => match &confirm.request {
            Command::Mutation(ops::Mutation {
                mutation: MutationCommand::Archive { message_ids },
                ..
            }) => {
                assert_eq!(message_ids.len(), 3);
            }
            other => panic!("Expected Archive bulk request, got {other:?}"),
        },
        None => panic!("Expected pending bulk confirmation"),
    }
}

#[test]
fn snooze_action_opens_modal_then_queues_request() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();

    app.apply(Action::Snooze);
    assert!(app.modals.snooze_panel.visible);
    app.modals.snooze_panel.selected_index = 1;

    app.apply(Action::Snooze);
    assert!(!app.modals.snooze_panel.visible);
    assert_eq!(app.pending_mutation_queue.len(), 1);
    match &app.pending_mutation_queue[0].request {
        Command::Snooze(ops::Snooze {
            message_id,
            wake_at,
        }) => {
            assert_eq!(message_id, &app.mailbox.envelopes[0].id);
            assert!(*wake_at > chrono::Utc::now());
        }
        other => panic!("expected snooze request, got {other:?}"),
    }
}

fn pending_session() -> mxr_sdk::types::AuthSessionData {
    mxr_sdk::types::AuthSessionData {
        session_id: mxr_sdk::types::AuthSessionId("test-session".into()),
        state: mxr_sdk::types::AuthSessionStateData::WaitingForUser,
        flow: mxr_sdk::types::AuthFlowData::Device,
        account_key: "test-key".into(),
        auth_url: None,
        user_code: Some("ABC-DEF".into()),
        verification_uri: None,
        expires_at_unix: None,
        poll_interval_secs: Some(1),
        message: None,
        error: None,
    }
}

fn authorized_session() -> mxr_sdk::types::AuthSessionData {
    mxr_sdk::types::AuthSessionData {
        session_id: mxr_sdk::types::AuthSessionId("test-session".into()),
        state: mxr_sdk::types::AuthSessionStateData::Authorized,
        flow: mxr_sdk::types::AuthFlowData::Device,
        account_key: "test-key".into(),
        auth_url: None,
        user_code: None,
        verification_uri: None,
        expires_at_unix: None,
        poll_interval_secs: None,
        message: None,
        error: None,
    }
}

#[tokio::test(start_paused = true)]
async fn auth_session_poller_retries_after_transient_error() {
    use crate::async_result::AsyncResult;
    use tokio::sync::mpsc;

    let (mxr, mut daemon) = mxr_sdk::testing::daemon();
    let (result_tx, mut result_rx) = mpsc::unbounded_channel::<AsyncResult>();

    let account = mxr_sdk::types::AccountConfigData {
        color: None,
        tag: None,
        key: "test".into(),
        name: "Test".into(),
        email: "test@example.com".into(),
        enabled: true,
        sync: None,
        send: None,
        is_default: false,
    };

    tokio::spawn(async move {
        let call = daemon.next_call().await.unwrap();
        call.reply(Reply::AuthSession {
            session: pending_session(),
        });
        tokio::time::advance(std::time::Duration::from_secs(2)).await;

        let call = daemon.next_call().await.unwrap();
        call.fail(Error::Disconnected {
            message: "transient".into(),
        });
        tokio::time::advance(std::time::Duration::from_secs(2)).await;

        let call = daemon.next_call().await.unwrap();
        call.reply(Reply::AuthSession {
            session: authorized_session(),
        });
    });

    super::super::spawn_outlook_auth_session(&mxr, result_tx, account, false).await;

    let mut got_auth_session = false;
    while let Ok(result) = result_rx.try_recv() {
        if matches!(result, AsyncResult::AuthSession(_)) {
            got_auth_session = true;
        }
    }
    assert!(
        got_auth_session,
        "poller must deliver AuthSession after recovering from one error"
    );
}

#[tokio::test(start_paused = true)]
async fn auth_session_poller_aborts_after_max_consecutive_failures() {
    use crate::async_result::AsyncResult;
    use tokio::sync::mpsc;

    let (mxr, mut daemon) = mxr_sdk::testing::daemon();
    let (result_tx, mut result_rx) = mpsc::unbounded_channel::<AsyncResult>();

    let account = mxr_sdk::types::AccountConfigData {
        color: None,
        tag: None,
        key: "test".into(),
        name: "Test".into(),
        email: "test@example.com".into(),
        enabled: true,
        sync: None,
        send: None,
        is_default: false,
    };

    tokio::spawn(async move {
        let call = daemon.next_call().await.unwrap();
        call.reply(Reply::AuthSession {
            session: pending_session(),
        });

        for _ in 0..5u32 {
            tokio::time::advance(std::time::Duration::from_secs(2)).await;
            let call = daemon.next_call().await.unwrap();
            call.fail(Error::Disconnected {
                message: "persistent".into(),
            });
        }
    });

    super::super::spawn_outlook_auth_session(&mxr, result_tx, account, false).await;

    let mut got_account_op_err = false;
    while let Ok(result) = result_rx.try_recv() {
        if matches!(result, AsyncResult::AccountOperation(Err(_))) {
            got_account_op_err = true;
        }
    }
    assert!(
        got_account_op_err,
        "poller must deliver AccountOperation(Err) after 5 consecutive failures"
    );
}

#[test]
fn saving_a_new_or_edited_account_never_asks_to_become_the_default_sender() {
    for is_new_account in [true, false] {
        let mut app = App::new();
        app.screen = Screen::Accounts;
        app.accounts.page.accounts = vec![test_draft_account(AccountId::new(), false)];
        app.accounts.page.selected_index = 0;
        let form = &mut app.accounts.page.form;
        form.visible = true;
        form.is_new_account = is_new_account;
        form.mode = AccountFormMode::ImapSmtp;
        form.key = "side".into();
        form.email = "me@example.com".into();
        form.imap_host = "imap.example.com".into();
        form.imap_port = "993".into();
        form.imap_password = "imap-secret".into();
        form.smtp_host = "smtp.example.com".into();
        form.smtp_port = "587".into();
        form.smtp_password = "smtp-secret".into();

        app.apply(Action::SaveAccountForm);

        let pending = app.accounts.pending_save.take().unwrap();
        assert!(!pending.is_default, "new account: {is_new_account}");
    }
}

fn imap_form_with_email(email: &str) -> App {
    let mut app = App::new();
    app.screen = Screen::Accounts;
    let form = &mut app.accounts.page.form;
    form.visible = true;
    form.is_new_account = true;
    form.mode = AccountFormMode::ImapSmtp;
    form.active_field = 3;
    form.editing_field = true;
    form.email = email.into();
    app
}

fn discovered(smtp_port: u16) -> AccountDiscoveryData {
    let server = |host: &str, port| DiscoveredServerData {
        host: host.into(),
        port,
        tls_mode: TlsMode::Implicit,
        username: "jane@gmx.de".into(),
    };
    AccountDiscoveryData {
        provider: DiscoveredProviderData::Imap,
        source: AccountDiscoverySourceData::ProviderDatabase,
        imap: Some(server("imap.gmx.net", 993)),
        smtp: Some(server("mail.gmx.net", smtp_port)),
    }
}

#[test]
fn leaving_the_email_field_looks_up_and_fills_the_mail_servers() {
    let mut app = imap_form_with_email("jane@gmx.de");
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        app.accounts.pending_discovery.take().as_deref(),
        Some("jane@gmx.de")
    );

    app.apply_account_discovery("jane@gmx.de", Ok(discovered(2465)));

    let form = &app.accounts.page.form;
    assert_eq!(
        (form.imap_host.as_str(), form.imap_port.as_str()),
        ("imap.gmx.net", "993")
    );
    assert_eq!(
        (form.smtp_host.as_str(), form.smtp_port.as_str()),
        ("mail.gmx.net", "2465")
    );
    assert_eq!(form.imap_username, "jane@gmx.de");
    assert_eq!(
        form.imap_tls_mode, None,
        "port 993 already means implicit TLS"
    );
    assert_eq!(form.smtp_tls_mode, Some(TlsMode::Implicit));
}

#[test]
fn a_lookup_never_replaces_servers_the_user_typed() {
    let mut app = imap_form_with_email("jane@gmx.de");
    app.accounts.page.form.imap_host = "mail.example.com".into();
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.accounts.pending_discovery.is_none());

    app.apply_account_discovery("jane@gmx.de", Ok(discovered(2465)));
    assert_eq!(app.accounts.page.form.imap_host, "mail.example.com");
}

#[test]
fn a_late_lookup_for_another_address_is_ignored() {
    let mut app = imap_form_with_email("jane@other.example");
    app.apply_account_discovery("jane@gmx.de", Ok(discovered(2465)));
    assert!(app.accounts.page.form.imap_host.is_empty());
}
