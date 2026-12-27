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
