use super::*;
use std::time::Duration;

fn states(operation: &ArchiveOperationData) -> Vec<ItemState> {
    operation.items.iter().map(|item| item.state).collect()
}

async fn in_inbox(state: &AppState, id: &mxr_core::MessageId) -> bool {
    state
        .store
        .get_envelope(id)
        .await
        .unwrap()
        .unwrap()
        .label_provider_ids
        .iter()
        .any(|label| label == "INBOX")
}

async fn mail_commits(state: &AppState) -> u64 {
    state
        .store
        .label_inputs_landed(Duration::from_secs(5))
        .await
        .unwrap()
}

async fn undo(state: &Arc<AppState>, operation: &ArchiveOperationData) {
    let message = IpcMessage {
        expected_workspace: None,
        id: 1,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(Request::UndoMutation {
            mutation_id: operation.mutation_id.clone(),
        }),
    };
    let answer = handle_request(state, &message).await.payload;
    assert!(
        matches!(
            answer,
            IpcPayload::Response(Response::Ok {
                data: ResponseData::Ack
            })
        ),
        "{answer:?}"
    );
}

#[tokio::test]
async fn archive_group_sends_one_call_and_one_mail_commit_and_can_be_undone() {
    let (state, provider, operation) = fixture_of(6).await;
    provider.group_label_changes(4);
    let before = mail_commits(&state).await;

    submit(&state, &operation).await.unwrap();
    let outcome = wait(&state, &operation).await;

    assert_eq!(states(&outcome), vec![ItemState::Completed; 6]);
    assert_eq!(provider.label_group_calls(), vec![4, 2]);
    assert_eq!(mail_commits(&state).await - before, 2);
    assert_completed_history(&state, &outcome).await;
    for item in &outcome.items {
        assert!(!in_inbox(&state, &item.message_id).await);
    }

    assert!(outcome.undo_available);
    undo(&state, &outcome).await;
    for item in &outcome.items {
        assert!(in_inbox(&state, &item.message_id).await);
    }
}

#[tokio::test]
async fn archive_group_that_fails_part_way_keeps_an_outcome_for_each_message() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    let refused = &operation.items[1];
    provider.fail_mutations_of(Some(&refused.provider_id));

    submit(&state, &operation).await.unwrap();
    let outcome = wait(&state, &operation).await;

    assert_eq!(
        states(&outcome),
        vec![
            ItemState::Completed,
            ItemState::NotExecuted,
            ItemState::Completed,
            ItemState::Completed,
        ]
    );
    assert!(in_inbox(&state, &refused.message_id).await);
    assert_completed_history(&state, &outcome).await;
    let undo = state
        .store
        .read_undo_entry(&operation.mutation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(undo.snapshots.len(), 3);
    assert!(undo
        .snapshots
        .iter()
        .all(|snapshot| snapshot.message_id != refused.message_id));
}

#[tokio::test]
async fn archive_group_that_loses_its_answer_stays_unknown_and_is_never_sent_again() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    provider.fail_mutations_after_accepting(true);

    submit(&state, &operation).await.unwrap();
    let outcome = wait(&state, &operation).await;
    assert_eq!(states(&outcome), vec![ItemState::Unknown; 4]);
    assert_completed_history(&state, &outcome).await;

    provider.fail_mutations_after_accepting(false);
    submit(&state, &operation).await.unwrap();
    let replayed = wait(&state, &operation).await;
    assert_eq!(states(&replayed), vec![ItemState::Unknown; 4]);
    assert_eq!(provider.label_group_calls(), vec![4]);
    let undo = state
        .store
        .read_undo_entry(&operation.mutation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(undo.snapshots.len(), 4);
    assert!(undo.snapshots.iter().all(|snapshot| snapshot.uncertain));
}

#[tokio::test]
async fn messages_with_an_unclear_archive_can_be_archived_again() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    provider.fail_mutations_after_accepting(true);
    submit(&state, &operation).await.unwrap();
    wait(&state, &operation).await;
    provider.fail_mutations_after_accepting(false);

    let identity = ArchiveIdentityData {
        operation_id: uuid::Uuid::now_v7().to_string(),
        ..operation.identity.clone()
    };
    let ResponseData::ArchiveOperation { operation: again } =
        super::super::super::archive_recovery::preview(&state, &identity, &mutation(&operation))
            .await
            .unwrap()
    else {
        panic!("preview");
    };
    submit(&state, &again).await.unwrap();

    let outcome = wait(&state, &again).await;
    assert_eq!(states(&outcome), vec![ItemState::Completed; 4]);
    for item in &outcome.items {
        assert!(!in_inbox(&state, &item.message_id).await);
    }
}

#[tokio::test]
async fn archive_group_leaves_out_a_message_that_left_the_inbox_after_the_review() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    let moved = &operation.items[2];
    let inbox = state
        .store
        .list_labels_by_account(&moved.account_id)
        .await
        .unwrap()
        .into_iter()
        .find(|label| label.provider_id == "INBOX")
        .unwrap();
    state
        .store
        .remove_message_label(&moved.message_id, &inbox.id, mxr_core::EventSource::User)
        .await
        .unwrap();

    submit(&state, &operation).await.unwrap();
    let outcome = wait(&state, &operation).await;

    assert_eq!(
        states(&outcome),
        vec![
            ItemState::Completed,
            ItemState::Completed,
            ItemState::NotExecuted,
            ItemState::Completed,
        ]
    );
    assert!(outcome.items[2]
        .reason
        .as_deref()
        .is_some_and(|reason| reason.contains("changed after you chose it")));
    assert_eq!(provider.label_group_calls(), vec![3]);
}

#[tokio::test]
async fn archive_group_without_a_stored_intent_sends_nothing() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    sqlx::query("CREATE TRIGGER archive_failure BEFORE UPDATE ON mutation_jobs WHEN json_extract(NEW.data_json, '$.items[0].state') = 'unknown' BEGIN SELECT RAISE(FAIL, 'injected persistence failure'); END")
        .execute(state.store.writer())
        .await
        .unwrap();

    submit(&state, &operation).await.unwrap();
    let outcome = wait(&state, &operation).await;

    assert_eq!(states(&outcome), vec![ItemState::Pending; 4]);
    assert!(provider.label_group_calls().is_empty());
}

#[tokio::test]
async fn archive_group_that_cannot_store_its_result_keeps_receipts_and_never_repeats() {
    let (state, provider, operation) = fixture_of(4).await;
    provider.group_label_changes(4);
    sqlx::query("CREATE TRIGGER archive_history_failure BEFORE INSERT ON event_log WHEN NEW.category = 'mutation' BEGIN SELECT RAISE(ABORT, 'injected history failure'); END")
        .execute(state.store.writer())
        .await
        .unwrap();

    submit(&state, &operation).await.unwrap();
    let failed = wait(&state, &operation).await;
    assert_eq!(states(&failed), vec![ItemState::ProviderSucceeded; 4]);
    for item in &failed.items {
        assert!(in_inbox(&state, &item.message_id).await);
    }

    sqlx::query("DROP TRIGGER archive_history_failure")
        .execute(state.store.writer())
        .await
        .unwrap();
    submit(&state, &operation).await.unwrap();
    let replayed = wait(&state, &operation).await;
    assert_eq!(states(&replayed), vec![ItemState::ProviderSucceeded; 4]);
    assert_eq!(provider.label_group_calls(), vec![4]);
}

#[tokio::test]
async fn undo_mid_archive_stops_remaining_batches_undoes_ran_subset_and_stays_stopped_after_restart(
) {
    let (state, provider, operation) = fixture_of(12).await;
    provider.group_label_changes(4);
    let (batch2_started, batch2_release) = provider.set_label_group_gate(2);

    submit(&state, &operation).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), batch2_started.notified())
        .await
        .expect("second batch should start");

    let mid_undo = state
        .store
        .read_undo_entry(&operation.mutation_id)
        .await
        .unwrap()
        .expect("undo entry must exist incrementally after first batch");
    assert_eq!(mid_undo.snapshots.len(), 4);

    let undo_state = Arc::clone(&state);
    let undo_op = operation.clone();
    let undo_task = tokio::spawn(async move {
        undo(&undo_state, &undo_op).await;
    });

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let current = query(&state, &operation).await;
        if current.stop_requested {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "stop_requested should be persisted promptly"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    batch2_release.notify_one();
    tokio::time::timeout(Duration::from_secs(5), undo_task)
        .await
        .expect("undo should finish once the in-flight batch ends")
        .unwrap();

    let stopped = query(&state, &operation).await;
    assert!(stopped.stop_requested);
    assert!(!stopped.running);
    assert!(stopped.settled());
    assert_eq!(
        states(&stopped),
        vec![
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::Completed,
            ItemState::NotExecuted,
            ItemState::NotExecuted,
            ItemState::NotExecuted,
            ItemState::NotExecuted,
        ]
    );
    for item in &stopped.items {
        assert!(in_inbox(&state, &item.message_id).await);
    }

    let calls_before_resubmit = provider.label_group_calls().len();
    submit(&state, &operation).await.unwrap();
    let after_resubmit = wait(&state, &operation).await;
    assert!(after_resubmit.stop_requested);
    assert_eq!(states(&after_resubmit), states(&stopped));
    assert_eq!(provider.label_group_calls().len(), calls_before_resubmit);

    let second_undo = IpcMessage {
        expected_workspace: None,
        id: 2,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(Request::UndoMutation {
            mutation_id: operation.mutation_id.clone(),
        }),
    };
    let answer = handle_request(&state, &second_undo).await.payload;
    assert!(
        matches!(answer, IpcPayload::Response(Response::Error { .. })),
        "a second undo must not re-create a consumed undo entry: {answer:?}"
    );
}

#[tokio::test]
async fn crash_mid_archive_keeps_incremental_undo_entry_for_completed_subset() {
    let (state, provider, operation) = fixture_of(12).await;
    provider.group_label_changes(4);
    let (batch2_started, _batch2_release) = provider.set_label_group_gate(2);

    let runner_state = Arc::clone(&state);
    let identity = operation.identity.clone();
    let runner_handle = tokio::spawn(async move {
        let _ = crate::handler::archive_recovery::run_for_test(&runner_state, &identity).await;
    });
    tokio::time::timeout(Duration::from_secs(5), batch2_started.notified())
        .await
        .expect("second batch should start after first batch finishes");

    runner_handle.abort();
    let _ = runner_handle.await;

    let after_restart = query(&state, &operation).await;
    assert!(
        after_restart.undo_available,
        "restart after mid-archive crash must preserve undo for completed subset"
    );
    let stored_undo = state
        .store
        .read_undo_entry(&operation.mutation_id)
        .await
        .unwrap()
        .expect("incremental undo entry must survive mid-archive crash");
    assert_eq!(stored_undo.snapshots.len(), 4);
    for item in &after_restart.items[..4] {
        assert!(!in_inbox(&state, &item.message_id).await);
    }
    for item in &after_restart.items[8..] {
        assert!(in_inbox(&state, &item.message_id).await);
    }

    undo(&state, &operation).await;
    for item in &after_restart.items {
        assert!(in_inbox(&state, &item.message_id).await);
    }
    let after_undo = query(&state, &operation).await;
    assert!(after_undo.stop_requested);
    for item in &after_undo.items[8..] {
        assert_eq!(item.state, ItemState::NotExecuted);
    }
}
