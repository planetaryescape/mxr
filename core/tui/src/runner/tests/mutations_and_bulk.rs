use super::*;
use mxr_sdk::{ops, Command};

#[test]
fn paired_remote_open_does_not_auto_mark_unread_message_read() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.envelopes[0].flags = MessageFlags::empty();
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.configure_paired_remote_session(vec![mxr_core::RemoteCapability::MailRead]);

    app.apply(Action::OpenSelected);
    app.expire_pending_preview_read_for_tests();
    app.tick();

    assert!(!app.mailbox.envelopes[0].flags.contains(MessageFlags::READ));
    assert!(!app
        .mailbox
        .viewing_envelope
        .as_ref()
        .unwrap()
        .flags
        .contains(MessageFlags::READ));
    assert!(app.pending_mutation_queue.is_empty());
}

#[test]
fn paired_remote_triage_grant_unlocks_auto_mark_read_and_triage_while_gating_send_and_ai() {
    use mxr_core::RemoteCapability::{MailRead, MailTriage};

    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(2);
    app.mailbox.envelopes[0].flags = MessageFlags::empty();
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.configure_paired_remote_session(vec![MailRead, MailTriage]);

    assert!(!app.is_paired_remote_read_only());

    app.apply(Action::OpenSelected);
    app.expire_pending_preview_read_for_tests();
    app.tick();
    assert!(app.mailbox.envelopes[0].flags.contains(MessageFlags::READ));
    assert_eq!(app.pending_mutation_queue.len(), 1);
    app.pending_mutation_queue.clear();

    app.apply(Action::Archive);
    assert_eq!(app.pending_mutation_queue.len(), 1);
    app.pending_mutation_queue.clear();

    app.apply(Action::Compose);
    assert!(!app.compose.compose_picker.visible);
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-send")));
    assert!(app
        .toasts
        .visible(std::time::Instant::now())
        .iter()
        .any(|toast| toast.text.contains("--allow-send")));

    app.apply(Action::SummarizeCurrentThread);
    assert!(app.pending_summary_requests.is_empty());
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-ai")));
    assert!(app
        .toasts
        .visible(std::time::Instant::now())
        .iter()
        .any(|toast| toast.text.contains("--allow-ai")));
}

#[test]
fn paired_remote_read_only_blocks_triage_send_and_ai_with_grant_flags() {
    use mxr_core::RemoteCapability::MailRead;

    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.configure_paired_remote_session(vec![MailRead]);

    assert!(app.is_paired_remote_read_only());
    assert!(app
        .paired_remote_startup_status()
        .contains("reading and downloads are available"));

    app.apply(Action::Archive);
    assert!(app.pending_mutation_queue.is_empty());
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-triage")));

    app.apply(Action::Reply);
    assert!(app.compose.pending_compose.is_none());
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-send")));

    app.apply(Action::DraftWithOptions);
    assert!(!app.modals.draft_options.visible);
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-ai")));
}

#[test]
fn paired_remote_send_and_ai_grants_unlock_their_respective_actions() {
    use mxr_core::RemoteCapability::{MailAi, MailRead, MailSend, MailTriage};

    let mut send_app = App::new();
    send_app.mailbox.envelopes = make_test_envelopes(1);
    send_app.mailbox.all_envelopes = send_app.mailbox.envelopes.clone();
    send_app.configure_paired_remote_session(vec![MailRead, MailTriage, MailSend]);

    send_app.apply(Action::Reply);
    assert!(send_app.compose.pending_compose.is_some());

    send_app.apply(Action::DraftAssistCurrentThread);
    assert!(send_app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-ai")));

    let mut ai_app = App::new();
    ai_app.mailbox.envelopes = make_test_envelopes(1);
    ai_app.mailbox.all_envelopes = ai_app.mailbox.envelopes.clone();
    ai_app.configure_paired_remote_session(vec![MailRead, MailTriage, MailAi]);

    ai_app.apply(Action::DraftWithOptions);
    assert!(ai_app.modals.draft_options.visible);

    ai_app.apply(Action::Reply);
    assert!(ai_app.compose.pending_compose.is_none());
    assert!(ai_app
        .status_message
        .as_deref()
        .is_some_and(|msg| msg.contains("--allow-send")));
}

#[test]
fn auth_required_form_generates_secret_refs_from_account_key() {
    let mut app = App::new();
    app.screen = Screen::Accounts;
    app.accounts.page.form.visible = true;
    app.accounts.page.form.is_new_account = true;
    app.accounts.page.form.mode = crate::app::AccountFormMode::ImapSmtp;
    app.accounts.page.form.key = "work".into();
    app.accounts.page.form.email = "me@example.com".into();
    app.accounts.page.form.imap_host = "imap.example.com".into();
    app.accounts.page.form.imap_port = "993".into();
    app.accounts.page.form.imap_password = "imap-secret".into();
    app.accounts.page.form.smtp_host = "smtp.example.com".into();
    app.accounts.page.form.smtp_port = "587".into();
    app.accounts.page.form.smtp_password = "smtp-secret".into();

    app.apply(Action::TestAccountForm);

    let pending = app.accounts.pending_test.take().unwrap();
    match pending.sync.unwrap() {
        mxr_sdk::types::AccountSyncConfigData::Imap { password_ref, .. } => {
            assert_eq!(password_ref, "mxr/work-imap");
        }
        other => panic!("expected imap config, got {other:?}"),
    }
    match pending.send.unwrap() {
        mxr_sdk::types::AccountSendConfigData::Smtp { password_ref, .. } => {
            assert_eq!(password_ref, "mxr/work-smtp");
        }
        other => panic!("expected smtp config, got {other:?}"),
    }
}

#[test]
fn search_screen_typing_updates_results_and_queues_search() {
    let mut app = App::new();
    let mut envelopes = make_test_envelopes(2);
    envelopes[0].subject = "crates.io release".into();
    envelopes[0].snippet = "mxr publish".into();
    envelopes[1].subject = "support request".into();
    envelopes[1].snippet = "billing".into();
    app.mailbox.envelopes = envelopes.clone();
    app.mailbox.all_envelopes = envelopes;

    app.apply(Action::OpenSearchScreen);
    app.search.page.query.clear();
    app.search.page.results = app.mailbox.all_envelopes.clone();

    for ch in "crate".chars() {
        let action = app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        assert!(action.is_none());
    }

    assert_eq!(app.search.page.query, "crate");
    assert!(app.search.page.results.is_empty());
    assert!(!app.search.page.loading_more);
    assert!(!app.search.page.count_pending);
    assert_eq!(
        app.search.page.ui_status,
        crate::app::SearchUiStatus::Debouncing
    );
    assert_eq!(
        app.search.pending_debounce,
        Some(crate::app::PendingSearchDebounce {
            query: "crate".into(),
            mode: mxr_core::SearchMode::Lexical,
            session_id: app.search.page.session_id,
            due_at: app
                .search
                .pending_debounce
                .as_ref()
                .map(|pending| pending.due_at)
                .expect("debounce timer should be set"),
        })
    );
    assert!(app.search.pending.is_none());
    assert!(app.search.pending_count.is_none());
}

#[test]
fn visual_line_selection_expands_thread_rows_not_flat_envelope_indices() {
    let mut app = App::new();

    let mut envelopes = make_test_envelopes(3);
    let thread0 = ThreadId::new();
    let thread1 = ThreadId::new();
    envelopes[0].thread_id = thread0.clone();
    envelopes[1].thread_id = thread0;
    envelopes[2].thread_id = thread1;
    app.mailbox.envelopes = envelopes.clone();
    app.mailbox.all_envelopes = envelopes.clone();

    assert_eq!(app.mailbox.mail_list_mode, MailListMode::Threads);
    assert_eq!(
        app.mail_list_rows().len(),
        2,
        "two threads collapse to two rows"
    );

    app.apply(Action::VisualLineMode);
    assert_eq!(app.mailbox.visual_anchor, Some(0));
    app.apply(Action::MoveDown);
    assert_eq!(app.mailbox.selected_index, 1);

    let expected: std::collections::HashSet<MessageId> =
        envelopes.iter().map(|env| env.id.clone()).collect();
    assert_eq!(
        app.mailbox.selected_set, expected,
        "visual-line selection must expand each row to all its thread member ids"
    );

    let flat_slice: std::collections::HashSet<MessageId> =
        envelopes[0..2].iter().map(|env| env.id.clone()).collect();
    assert_ne!(
        app.mailbox.selected_set, flat_slice,
        "must not select the flat envelope slice — in Threads mode row index is not envelope index"
    );
}

#[test]
fn recoverable_archive_never_automatically_creates_a_retry_identity() {
    assert!(!super::super::mutation_can_auto_retry(
        &ops::Mutation::new(MutationCommand::Archive {
            message_ids: vec![MessageId::new()]
        })
        .into()
    ));
    assert!(super::super::mutation_can_auto_retry(
        &ops::Mutation::new(MutationCommand::SetRead {
            message_ids: vec![MessageId::new()],
            read: true
        })
        .into()
    ));
}

#[test]
fn archive_preview_retains_selection_without_queueing_a_mutation() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    let selected = app.mailbox.envelopes[0].id.clone();
    app.apply(Action::PreviewArchiveSelection);
    assert_eq!(app.pending_archive_preview, Some(vec![selected]));
    assert!(app.pending_mutation_queue.is_empty());
    assert!(app.modals.platform.visible && app.modals.platform.loading);
}

#[test]
fn partial_archive_error_keeps_undo_for_confirmed_completed_items() {
    use mxr_sdk::types::{
        ArchiveIdentityData, ArchiveItemData, ArchiveItemStateData, ArchiveOperationData,
        ArchiveWorkspaceData,
    };
    let completed = ArchiveItemData {
        message_id: MessageId::new(),
        account_id: mxr_core::AccountId::new(),
        provider_id: "synthetic".into(),
        prior_flags_bits: 0,
        prior_label_provider_ids: vec!["INBOX".into()],
        was_inbox: true,
        state: ArchiveItemStateData::Completed,
        reason: None,
    };
    let mut unknown = completed.clone();
    unknown.message_id = MessageId::new();
    unknown.state = ArchiveItemStateData::Unknown;
    let operation = ArchiveOperationData {
        identity: ArchiveIdentityData {
            operation_id: "op".into(),
            caller_id: "caller".into(),
            workspace: ArchiveWorkspaceData {
                workspace_id: "workspace".into(),
                recovery_generation: "generation".into(),
            },
        },
        review_id: "review".into(),
        mutation_id: "retained-undo".into(),
        accepted: true,
        undo_available: true,
        running: false,
        stop_requested: false,
        started_at: 0,
        items: vec![completed, unknown],
    };
    let undo = super::super::archive_partial_undo(
        Some(serde_json::to_value(operation).unwrap()),
        "Archived",
    )
    .unwrap();
    assert_eq!(undo.count, 1);
    assert!(
        matches!(undo.action, crate::app::UndoAction::Mutations(ids) if ids == vec!["retained-undo".to_string()])
    );
}

#[test]
fn undo_after_a_change_with_no_undo_leaves_an_older_change_alone() {
    let mut app = App::new();
    app.set_pending_undo(crate::app::PendingUndo {
        action: crate::app::UndoAction::Mutations(vec!["older".into()]),
        verb_past: "Archived".into(),
        count: 1,
        applied_at: std::time::Instant::now() - std::time::Duration::from_secs(1),
    });
    app.mailbox.envelopes = make_test_envelopes(1);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Archive);
    let newer = app.pending_mutation_queue.remove(0).id;

    app.apply(Action::UndoLastMutation);
    app.finish_pending_mutation(newer);
    app.run_undo_when_settled();

    assert!(app.pending_mutation_queue.is_empty());
    assert!(app.pending_undo.is_some());
}

#[test]
fn undo_pressed_before_the_daemon_answers_waits_and_undoes_that_change() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(2);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Archive);
    assert_eq!(app.pending_mutation_count, 1);
    let archive = app.pending_mutation_queue.remove(0).id;

    app.apply(Action::UndoLastMutation);
    app.run_undo_when_settled();
    assert!(app.pending_mutation_queue.is_empty());

    app.set_pending_undo(crate::app::PendingUndo {
        action: crate::app::UndoAction::Mutations(vec!["mutation-1".into()]),
        verb_past: "Archived".into(),
        count: 1,
        applied_at: std::time::Instant::now(),
    });
    app.finish_pending_mutation(archive);
    app.run_undo_when_settled();

    assert!(app.pending_undo.is_none());
    assert_eq!(app.pending_mutation_queue.len(), 1);
}

fn archived_undo(mutation: &str) -> crate::app::PendingUndo {
    crate::app::PendingUndo {
        action: crate::app::UndoAction::Mutations(vec![mutation.into()]),
        verb_past: "Archived".into(),
        count: 1,
        applied_at: std::time::Instant::now(),
    }
}

#[test]
fn undo_waits_for_the_newest_change_when_an_older_one_answers_late() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    app.mailbox.envelopes = make_test_envelopes(3);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Archive);
    app.apply(Action::Archive);
    let older = app.pending_mutation_queue.remove(0).id;
    let newer = app.pending_mutation_queue.remove(0).id;

    app.apply(Action::UndoLastMutation);
    app.capture_undo(older, archived_undo("older"));
    app.finish_pending_mutation(older);
    app.run_undo_when_settled();
    assert!(app.pending_mutation_queue.is_empty());

    app.capture_undo(newer, archived_undo("newer"));
    app.finish_pending_mutation(newer);
    app.run_undo_when_settled();
    assert!(matches!(
        &app.pending_mutation_queue[0].request,
        Command::UndoMutation(ops::UndoMutation { mutation_id }) if mutation_id == "newer"
    ));
}

#[test]
fn an_older_changes_late_answer_does_not_replace_the_newer_undo() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    app.mailbox.envelopes = make_test_envelopes(3);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Archive);
    app.apply(Action::Archive);
    let older = app.pending_mutation_queue.remove(0).id;
    let newer = app.pending_mutation_queue.remove(0).id;

    app.capture_undo(newer, archived_undo("newer"));
    app.finish_pending_mutation(newer);
    app.capture_undo(older, archived_undo("older"));
    app.finish_pending_mutation(older);
    app.apply(Action::UndoLastMutation);

    assert!(matches!(
        &app.pending_mutation_queue[0].request,
        Command::UndoMutation(ops::UndoMutation { mutation_id }) if mutation_id == "newer"
    ));
}

#[test]
fn a_failure_elsewhere_keeps_the_row_to_return_to() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    app.mailbox.envelopes = make_test_envelopes(3);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Star);
    let star = app.pending_mutation_queue.remove(0).id;
    app.apply(Action::Trash);
    let trash = app.pending_mutation_queue.remove(0).id;
    let removed = app.mailbox.last_removed.clone();
    assert!(removed.is_some());

    let error = mxr_core::MxrError::Ipc("refused".into());
    app.handle_mutation_failure_result(star, false, &error);
    assert_eq!(app.mailbox.last_removed, removed);

    app.handle_mutation_failure_result(trash, false, &error);
    assert!(app.mailbox.last_removed.is_none());
}

#[test]
fn undo_in_search_puts_the_result_back_where_it_was_once_the_daemon_agrees() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    let results = make_test_envelopes(3);
    app.screen = crate::app::Screen::Search;
    app.search.page.results = results.clone();
    app.search.page.selected_index = 1;

    app.apply(Action::Trash);
    let trash = app.pending_mutation_queue.remove(0).id;
    assert_eq!(app.search.page.results.len(), 2);
    app.capture_undo(trash, archived_undo("archive"));
    app.finish_pending_mutation(trash);

    app.apply(Action::UndoLastMutation);
    let undo = app.pending_mutation_queue.remove(0).id;
    assert_eq!(app.search.page.results.len(), 2);
    let error = mxr_core::MxrError::Ipc("refused".into());
    app.finish_pending_mutation(undo);
    app.handle_mutation_failure_result(undo, false, &error);
    assert_eq!(app.search.page.results.len(), 2);

    app.capture_undo(undo, archived_undo("archive"));
    app.apply(Action::UndoLastMutation);
    let undo = app.pending_mutation_queue.remove(0).id;
    app.complete_mutation(undo, crate::app::MutationEffect::RefreshList, true);

    let ids = |list: &[mxr_core::types::Envelope]| {
        list.iter().map(|row| row.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&app.search.page.results), ids(&results));
    assert_eq!(app.search.page.selected_index, 1);
}

#[test]
fn undo_of_a_mailbox_change_leaves_an_older_search_removal_alone() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    let results = make_test_envelopes(2);
    app.screen = crate::app::Screen::Search;
    app.search.page.results = results.clone();
    app.apply(Action::Trash);
    let first = app.pending_mutation_queue.remove(0).id;
    app.complete_mutation(
        first,
        crate::app::MutationEffect::RemoveFromList(results[0].id.clone()),
        true,
    );
    app.finish_pending_mutation(first);

    app.screen = crate::app::Screen::Mailbox;
    app.mailbox.envelopes = make_test_envelopes(2);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.apply(Action::Trash);
    let second = app.pending_mutation_queue.remove(0).id;
    app.capture_undo(second, archived_undo("second"));
    app.finish_pending_mutation(second);
    app.apply(Action::UndoLastMutation);
    let undo = app.pending_mutation_queue.remove(0).id;
    app.complete_mutation(undo, crate::app::MutationEffect::RefreshList, true);

    assert_eq!(app.search.page.results.len(), 1);
}

#[test]
fn a_sweep_that_answers_late_does_not_replace_a_newer_undo() {
    let mut app = App::new();
    app.mailbox.envelopes = make_test_envelopes(2);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    app.sweep_change = Some(app.mutation_id_generator.next_id());
    app.apply(Action::Trash);
    let newer = app.pending_mutation_queue.remove(0).id;
    app.capture_undo(newer, archived_undo("newer"));
    app.finish_pending_mutation(newer);

    app.finish_sweep(2, vec!["sweep".into()]);

    assert!(matches!(
        app.pending_undo.as_ref().map(|undo| &undo.action),
        Some(crate::app::UndoAction::Mutations(ids)) if ids == &["newer".to_string()]
    ));
}

#[test]
fn undo_returns_the_cursor_to_the_row_that_came_back() {
    let mut app = App::new();
    app.mailbox.mail_list_mode = crate::app::MailListMode::Messages;
    app.mailbox.envelopes = make_test_envelopes(4);
    app.mailbox.all_envelopes = app.mailbox.envelopes.clone();
    let before = app.mailbox.envelopes.clone();
    let rows = app.mail_list_rows();
    let archived = rows[1].representative.id.clone();
    app.mailbox.selected_index = 1;

    app.apply_removed_message_ids(std::slice::from_ref(&archived));
    app.set_pending_undo(crate::app::PendingUndo {
        action: crate::app::UndoAction::Mutations(vec!["mutation-1".into()]),
        verb_past: "Archived".into(),
        count: 1,
        applied_at: std::time::Instant::now(),
    });
    app.mailbox.selected_index = 2;
    app.apply(Action::UndoLastMutation);
    crate::daemon_events::apply_all_envelopes_refresh(&mut app, before);

    assert_eq!(app.selected_mail_row().unwrap().representative.id, archived);
}
