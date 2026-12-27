use super::desk::{Fixture, ME};
use super::*;
use mxr_core::id::{LabelId, MessageId, ThreadId};
use mxr_core::types::{Envelope, Label, LabelKind};
use mxr_core::MessageFlags;
use mxr_provider_fake::RecordedMutation;
use std::collections::HashSet;
use std::time::Duration;

async fn fixture(count: usize) -> (Fixture, Vec<MessageId>) {
    let fx = Fixture::new().await;
    fx.fake.group_label_changes(1000);
    add_label(&fx, "TRASH", Some(mxr_core::Role::Trash)).await;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        let message = fx
            .message(
                &ThreadId::new(),
                "maya@example.com",
                ME,
                chrono::Duration::days(1),
                None,
            )
            .await;
        ids.push(message.id);
    }
    (fx, ids)
}

async fn add_label(fx: &Fixture, name: &str, role: Option<mxr_core::Role>) {
    fx.state
        .store
        .upsert_label(&Label {
            id: LabelId::from_scoped_provider_id(&fx.account, "fake", name),
            account_id: fx.account.clone(),
            name: name.into(),
            kind: if role.is_some() {
                LabelKind::System
            } else {
                LabelKind::User
            },
            color: None,
            provider_id: name.into(),
            unread_count: 0,
            total_count: 0,
            role,
        })
        .await
        .unwrap();
}

async fn answer(fx: &Fixture, payload: Request) -> IpcPayload {
    let message = IpcMessage {
        expected_workspace: None,
        id: 1,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(payload),
    };
    handle_request(&fx.state, &message).await.payload
}

async fn run_job(fx: &Fixture, mutation: MutationCommand) -> JobData {
    let started = answer(
        fx,
        Request::StartMutationJob {
            mutation,
            client_correlation_id: None,
        },
    )
    .await;
    let IpcPayload::Response(Response::Ok {
        data: ResponseData::JobStarted { job },
    }) = started
    else {
        panic!("the job should start: {started:?}");
    };
    for _ in 0..2000 {
        let current = answer(
            fx,
            Request::GetJob {
                job_id: job.job_id.clone(),
            },
        )
        .await;
        let IpcPayload::Response(Response::Ok {
            data: ResponseData::Job { job },
        }) = current
        else {
            panic!("the job should be readable: {current:?}");
        };
        if matches!(job.status, JobStatusData::Succeeded | JobStatusData::Failed) {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the job did not finish");
}

async fn undo(fx: &Fixture, undo_id: &str) -> Result<(), String> {
    let payload = Request::UndoMutation {
        mutation_id: undo_id.to_string(),
    };
    match answer(fx, payload).await {
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Ack,
        }) => Ok(()),
        IpcPayload::Response(Response::Error { message, .. }) => Err(message),
        other => panic!("unexpected undo answer: {other:?}"),
    }
}

async fn stored(fx: &Fixture, id: &MessageId) -> Envelope {
    fx.state.store.get_envelope(id).await.unwrap().unwrap()
}

async fn count_with(fx: &Fixture, ids: &[MessageId], label: &str) -> usize {
    let mut count = 0;
    for id in ids {
        let labels = stored(fx, id).await.label_provider_ids;
        count += usize::from(labels.iter().any(|known| known == label));
    }
    count
}

async fn count_flagged(fx: &Fixture, ids: &[MessageId], flag: MessageFlags) -> usize {
    let mut count = 0;
    for id in ids {
        count += usize::from(stored(fx, id).await.flags.contains(flag));
    }
    count
}

async fn mail_commits(fx: &Fixture) -> u64 {
    let wait = Duration::from_secs(5);
    fx.state.store.label_inputs_landed(wait).await.unwrap()
}

fn changed_at_provider(fx: &Fixture) -> Vec<String> {
    fx.fake
        .mutations()
        .into_iter()
        .map(|mutation| match mutation {
            RecordedMutation::LabelsModified { provider_id, .. } => provider_id,
            other => panic!("a grouped change is a label change, got {other:?}"),
        })
        .collect()
}

fn trash(ids: &[MessageId]) -> MutationCommand {
    MutationCommand::Trash {
        message_ids: ids.to_vec(),
    }
}

fn set_read(ids: &[MessageId], read: bool) -> MutationCommand {
    MutationCommand::SetRead {
        message_ids: ids.to_vec(),
        read,
    }
}

#[tokio::test]
async fn a_bulk_trash_and_its_undo_send_a_few_calls_and_a_few_commits() {
    let (fx, ids) = fixture(120).await;
    let before = mail_commits(&fx).await;

    let job = run_job(&fx, trash(&ids)).await;

    assert_eq!(job.status, JobStatusData::Succeeded, "{job:?}");
    assert_eq!(job.progress.succeeded, 120);
    assert_eq!(fx.fake.label_group_calls(), vec![50, 50, 20]);
    assert!(
        mail_commits(&fx).await - before <= 6,
        "one commit for each group, and the count refreshes"
    );
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 0);
    assert_eq!(count_with(&fx, &ids, "TRASH").await, 120);
    let logged = fx
        .state
        .store
        .list_events(500, None, Some("mutation"))
        .await
        .unwrap();
    assert_eq!(logged.len(), 120, "history keeps a line for each message");

    assert_eq!(job.undo_ids.len(), 2);
    for undo_id in job.undo_ids.iter().rev() {
        undo(&fx, undo_id).await.unwrap();
    }
    assert_eq!(
        fx.fake.label_group_calls(),
        vec![50, 50, 20, 20, 50, 50],
        "the undo is grouped too"
    );
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 120);
    assert_eq!(count_with(&fx, &ids, "TRASH").await, 0);
    let labels = fx
        .state
        .store
        .list_labels_by_account(&fx.account)
        .await
        .unwrap();
    let inbox = labels.iter().find(|l| l.provider_id == "INBOX").unwrap();
    assert_eq!((inbox.total_count, inbox.unread_count), (120, 120));
}

#[tokio::test]
async fn undoing_a_bulk_mark_read_leaves_what_was_read_before_read() {
    let (fx, ids) = fixture(60).await;
    run_job(&fx, set_read(&ids[..10], true)).await;
    let already = fx.fake.label_group_calls().len();

    let job = run_job(&fx, set_read(&ids, true)).await;
    assert_eq!(count_flagged(&fx, &ids, MessageFlags::READ).await, 60);
    undo(&fx, &job.undo_ids[0]).await.unwrap();

    assert_eq!(fx.fake.label_group_calls()[already..], [50, 10, 40, 10]);
    assert_eq!(count_flagged(&fx, &ids[..10], MessageFlags::READ).await, 10);
    assert_eq!(count_flagged(&fx, &ids[10..], MessageFlags::READ).await, 0);
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 60);
}

#[tokio::test]
async fn a_bulk_star_and_a_bulk_label_go_in_groups_and_come_back() {
    let (fx, ids) = fixture(4).await;
    add_label(&fx, "Travel", None).await;
    let star = MutationCommand::Star {
        message_ids: ids.clone(),
        starred: true,
    };
    let label = MutationCommand::ModifyLabels {
        message_ids: ids.clone(),
        add: vec!["Travel".into()],
        remove: vec!["INBOX".into()],
    };

    let starred = run_job(&fx, star).await;
    let labelled = run_job(&fx, label).await;
    assert_eq!(fx.fake.label_group_calls(), vec![4, 4]);
    assert_eq!(count_flagged(&fx, &ids, MessageFlags::STARRED).await, 4);
    assert_eq!(count_with(&fx, &ids, "Travel").await, 4);
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 0);

    undo(&fx, &labelled.undo_ids[0]).await.unwrap();
    undo(&fx, &starred.undo_ids[0]).await.unwrap();
    assert_eq!(fx.fake.label_group_calls(), vec![4, 4, 4, 4]);
    assert_eq!(count_flagged(&fx, &ids, MessageFlags::STARRED).await, 0);
    assert_eq!(count_with(&fx, &ids, "Travel").await, 0);
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 4);
}

#[tokio::test]
async fn reading_and_archiving_a_group_is_one_call_and_so_is_its_undo() {
    let (fx, ids) = fixture(5).await;
    let job = run_job(
        &fx,
        MutationCommand::ReadAndArchive {
            message_ids: ids.clone(),
        },
    )
    .await;
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 0);
    assert_eq!(count_flagged(&fx, &ids, MessageFlags::READ).await, 5);

    undo(&fx, &job.undo_ids[0]).await.unwrap();
    assert_eq!(fx.fake.label_group_calls(), vec![5, 5]);
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 5);
    assert_eq!(count_flagged(&fx, &ids, MessageFlags::READ).await, 0);
}

#[tokio::test]
async fn a_message_the_server_refuses_stops_the_job_and_is_not_offered_for_undo() {
    let (fx, ids) = fixture(120).await;
    let refused = stored(&fx, &ids[60]).await;
    fx.fake.fail_mutations_of(Some(&refused.provider_id));

    let job = run_job(&fx, trash(&ids)).await;

    assert_eq!(job.status, JobStatusData::Failed);
    assert_eq!((job.progress.succeeded, job.progress.skipped), (99, 1));
    assert_eq!(count_with(&fx, &ids, "TRASH").await, 99);
    assert_eq!(count_with(&fx, &ids[60..61], "INBOX").await, 1);
    let entry = fx
        .state
        .store
        .read_undo_entry(&job.undo_ids[0])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(entry.snapshots.len(), 99);
    assert!(entry
        .snapshots
        .iter()
        .all(|snapshot| snapshot.message_id != ids[60] && !snapshot.uncertain));
}

#[tokio::test]
async fn a_group_that_loses_its_answer_is_not_sent_again_and_can_still_be_reversed() {
    let (fx, ids) = fixture(60).await;
    fx.fake.fail_mutations_after_accepting(true);

    let job = run_job(&fx, trash(&ids)).await;

    assert_eq!(job.status, JobStatusData::Failed);
    assert_eq!((job.progress.succeeded, job.progress.skipped), (0, 60));
    assert_eq!(
        fx.fake.label_group_calls(),
        vec![50],
        "sent once, then stopped"
    );
    let error = job.result.unwrap().accounts[0].error.clone().unwrap();
    assert!(error.contains("no clear answer"), "{error}");

    fx.fake.fail_mutations_after_accepting(false);
    undo(&fx, &job.undo_ids[0]).await.unwrap();
    assert_eq!(fx.fake.label_group_calls(), vec![50, 50]);
    let Some(RecordedMutation::LabelsModified { added, removed, .. }) =
        fx.fake.mutations().last().cloned()
    else {
        panic!("the undo should reverse the change it cannot see");
    };
    assert_eq!(
        (added, removed),
        (vec!["INBOX".into()], vec!["TRASH".into()])
    );
}

#[tokio::test]
async fn a_group_that_lost_its_answer_can_be_asked_for_again() {
    let (fx, ids) = fixture(60).await;
    fx.fake.fail_mutations_after_accepting(true);
    run_job(&fx, trash(&ids)).await;
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 60);

    fx.fake.fail_mutations_after_accepting(false);
    let again = run_job(&fx, trash(&ids)).await;

    assert_eq!(again.status, JobStatusData::Succeeded);
    assert_eq!(count_with(&fx, &ids, "TRASH").await, 60);
}

#[tokio::test]
async fn an_undo_that_loses_its_answer_says_so_and_waits_to_be_asked_again() {
    let (fx, ids) = fixture(60).await;
    let job = run_job(&fx, trash(&ids)).await;
    let undo_id = &job.undo_ids[0];
    fx.fake.fail_mutations_after_accepting(true);

    let answer = undo(&fx, undo_id).await.unwrap_err();

    assert!(
        answer.starts_with("undo: partly done: restored 0, 60 failed and can be retried"),
        "{answer}"
    );
    assert!(answer.contains("no clear answer"), "{answer}");
    assert_eq!(fx.fake.label_group_calls(), vec![50, 10, 50, 10]);
    assert_eq!(count_with(&fx, &ids, "TRASH").await, 60);

    fx.fake.fail_mutations_after_accepting(false);
    undo(&fx, undo_id).await.unwrap();
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 60);
}

#[tokio::test]
async fn an_undo_the_server_rate_limits_part_way_keeps_only_the_rest_for_a_retry() {
    let (fx, ids) = fixture(100).await;
    let job = run_job(&fx, trash(&ids)).await;
    let undo_id = &job.undo_ids[0];
    fx.fake.rate_limit_mutations_after(1, 1, 30);

    let answer = undo(&fx, undo_id).await.unwrap_err();

    assert!(
        answer.starts_with("undo: partly done: restored 50, 50 failed and can be retried"),
        "{answer}"
    );
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 50);

    let sent = changed_at_provider(&fx).len();
    undo(&fx, undo_id).await.unwrap();
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 100);
    let undone = changed_at_provider(&fx)[100..].to_vec();
    assert_eq!(undone.len() - (sent - 100), 50, "only the rest was sent");
    assert_eq!(undone.iter().collect::<HashSet<_>>().len(), 100);
}

#[tokio::test]
async fn an_undo_says_how_many_messages_it_cannot_restore() {
    let (fx, ids) = fixture(5).await;
    let job = run_job(&fx, trash(&ids)).await;
    let gone = stored(&fx, &ids[2]).await;
    fx.state
        .store
        .delete_messages_and_derived(&fx.account, std::slice::from_ref(&gone.provider_id))
        .await
        .unwrap();

    let answer = undo(&fx, &job.undo_ids[0]).await.unwrap_err();

    assert!(
        answer.starts_with("undo: partly done: restored 4, 1 cannot be restored"),
        "{answer}"
    );
    let kept: Vec<MessageId> = ids.iter().filter(|id| **id != ids[2]).cloned().collect();
    assert_eq!(count_with(&fx, &kept, "INBOX").await, 4);
}

#[tokio::test]
async fn a_provider_without_a_grouped_call_still_gets_one_call_for_each_message() {
    let (fx, ids) = fixture(3).await;
    fx.fake.group_label_changes(1);

    let job = run_job(&fx, trash(&ids)).await;
    undo(&fx, &job.undo_ids[0]).await.unwrap();

    assert!(fx.fake.label_group_calls().is_empty());
    let mutations = fx.fake.mutations();
    assert_eq!(mutations.len(), 6);
    assert!(mutations[..3]
        .iter()
        .all(|mutation| matches!(mutation, RecordedMutation::Trashed { .. })));
    assert_eq!(count_with(&fx, &ids, "INBOX").await, 3);
}
