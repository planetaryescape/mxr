use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::provider_push;
use crate::loops::{begin_sync_pass, finalize_sync_pass, run_sync_pass, SyncStarter, SyncWait};
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::{Envelope, EventSource, MessageDirection};
use mxr_core::MessageFlags;
use mxr_protocol::{ModeKindData, UpdatesLetGoData};
use mxr_provider_fake::RecordedMutation;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

async fn notices(fx: &Fixture, count: usize) -> Vec<Envelope> {
    let mut stored = Vec::new();
    for n in 0..count {
        let mut notice = fx
            .message(
                &ThreadId::new(),
                &format!("notifications@service{}.example", n % 4),
                ME,
                chrono::Duration::days(3),
                None,
            )
            .await;
        notice.subject = format!("Build {n} passed");
        fx.store_envelope(&notice, MessageDirection::Inbound).await;
        stored.push(notice);
    }
    stored
}

async fn let_go(fx: &Fixture, token: Option<String>) -> UpdatesLetGoData {
    let dry_run = token.is_none();
    match request(
        fx,
        Request::LetGoDigest {
            account_id: None,
            cut: None,
            source_key: None,
            line_id: None,
            selection_token: token,
            dry_run,
        },
    )
    .await
    {
        ResponseData::UpdatesLetGo { result } => result,
        other => panic!("expected a let-go, got {other:?}"),
    }
}

async fn let_go_of_all(fx: &Fixture) -> UpdatesLetGoData {
    let preview = let_go(fx, None).await;
    let run = let_go(fx, Some(preview.selection_token.clone())).await;
    assert_eq!(run.message_ids, preview.message_ids);
    run
}

async fn undo(fx: &Fixture, run: &UpdatesLetGoData) {
    request(
        fx,
        Request::UndoMutation {
            mutation_id: run.mutation_id.clone().expect("an undo id"),
        },
    )
    .await;
}

async fn mail_commits(fx: &Fixture) -> u64 {
    fx.state.store.label_inputs_landed(WAIT).await.unwrap()
}

async fn stored(fx: &Fixture, id: &MessageId) -> Envelope {
    fx.state.store.get_envelope(id).await.unwrap().unwrap()
}

fn in_inbox(envelope: &Envelope) -> bool {
    envelope.label_provider_ids.iter().any(|id| id == "INBOX")
}

async fn all_gone(fx: &Fixture, notices: &[Envelope]) -> bool {
    for notice in notices {
        let now = stored(fx, &notice.id).await;
        if in_inbox(&now) || !now.flags.contains(MessageFlags::READ) {
            return false;
        }
    }
    true
}

async fn all_back(fx: &Fixture, notices: &[Envelope]) -> bool {
    for notice in notices {
        let now = stored(fx, &notice.id).await;
        if !in_inbox(&now) || now.flags.contains(MessageFlags::READ) {
            return false;
        }
    }
    true
}

async fn waiting(fx: &Fixture) -> usize {
    fx.state
        .store
        .queued_pushes(&fx.account, u32::MAX)
        .await
        .unwrap()
        .len()
}

pub(super) async fn send_waiting_in(state: &Arc<AppState>) -> Option<Duration> {
    let mut sender = provider_push::Sender::new(state.clone());
    sender.run_until_idle().await;
    sender.next_wait()
}

async fn send_waiting(fx: &Fixture) -> Option<Duration> {
    send_waiting_in(&fx.state).await
}

#[tokio::test]
async fn letting_go_of_a_digest_is_one_change_and_so_is_its_undo() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 24).await;
    let preview = let_go(&fx, None).await;
    assert_eq!(preview.message_ids.len(), 24);
    let before = mail_commits(&fx).await;

    let run = let_go(&fx, Some(preview.selection_token)).await;
    assert_eq!(mail_commits(&fx).await, before + 1);
    assert!(all_gone(&fx, &notices).await);
    assert!(
        fx.fake.mutations().is_empty(),
        "the answer does not wait for the mail server"
    );

    undo(&fx, &run).await;
    assert_eq!(mail_commits(&fx).await, before + 2);
    assert!(all_back(&fx, &notices).await);
}

async fn read_mail_in_search(fx: &Fixture) -> usize {
    let search = Request::Search {
        limit_from_config: false,
        query: "is:read".into(),
        limit: 10,
        offset: 0,
        account_id: None,
        mode: None,
        sort: None,
        explain: false,
    };
    match request(fx, search).await {
        ResponseData::SearchResults { results, .. } => results.len(),
        other => panic!("expected search results, got {other:?}"),
    }
}

#[tokio::test]
async fn letting_go_and_its_undo_answer_before_search_catches_up() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 3).await;

    let run = let_go_of_all(&fx).await;
    assert_eq!(read_mail_in_search(&fx).await, 0);
    crate::handler::drain_search_reindex_pending(&fx.state).await;
    assert_eq!(read_mail_in_search(&fx).await, notices.len());

    undo(&fx, &run).await;
    assert_eq!(read_mail_in_search(&fx).await, notices.len());
    crate::handler::drain_search_reindex_pending(&fx.state).await;
    assert_eq!(read_mail_in_search(&fx).await, 0);
    assert!(fx
        .state
        .store
        .list_search_reindex_pending(10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn the_mail_server_hears_about_every_message_once() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 10).await;
    let_go_of_all(&fx).await;
    let shown = mail_commits(&fx).await;
    assert_eq!(waiting(&fx).await, 10);

    assert_eq!(send_waiting(&fx).await, None);
    assert_eq!(waiting(&fx).await, 0);
    let calls = fx.fake.mutations();
    for notice in &notices {
        let archived = calls
            .iter()
            .filter(|call| {
                matches!(call, RecordedMutation::LabelsModified { provider_id, removed, .. }
                    if provider_id == &notice.provider_id && removed == &["INBOX".to_string()])
            })
            .count();
        assert_eq!(archived, 1, "{}", notice.provider_id);
    }
    assert_eq!(calls.len(), 20, "one read and one archive each");
    assert_eq!(
        mail_commits(&fx).await,
        shown,
        "sending changes nothing on screen"
    );
}

#[tokio::test]
async fn a_failing_mail_server_keeps_the_change_and_gets_it_later() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 5).await;
    fx.fake.fail_label_changes(true);
    let run = let_go_of_all(&fx).await;
    assert!(run.items.iter().all(|item| item.error.is_none()));

    assert!(
        send_waiting(&fx).await.is_some(),
        "it asks to be tried again"
    );
    assert!(all_gone(&fx, &notices).await);
    assert_eq!(waiting(&fx).await, 5);

    fx.fake.fail_label_changes(false);
    assert_eq!(send_waiting(&fx).await, None);
    assert_eq!(waiting(&fx).await, 0);
    assert!(all_gone(&fx, &notices).await);
}

#[tokio::test]
async fn a_rate_limited_account_waits_as_long_as_it_was_told() {
    let fx = Fixture::new().await;
    notices(&fx, 3).await;
    fx.fake.rate_limit_next_mutations(1, 900);
    let_go_of_all(&fx).await;

    let mut sender = provider_push::Sender::new(fx.state.clone());
    sender.run_until_idle().await;
    let told = crate::handler::provider_call::rate_limit_wait(900);
    let wait = sender.next_wait().expect("a wait");
    assert!(wait <= told && wait > told / 2, "{wait:?} of {told:?}");
    sender.wake();
    sender.run_until_idle().await;
    assert!(fx.fake.mutations().is_empty(), "still held back");
}

#[tokio::test]
async fn one_message_the_mail_server_will_not_take_does_not_hold_up_the_rest() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 4).await;
    let_go_of_all(&fx).await;
    fx.fake.fail_mutations_of(Some(&notices[1].provider_id));
    assert!(send_waiting(&fx).await.is_some());
    assert!(send_waiting(&fx).await.is_some());
    assert_eq!(waiting(&fx).await, 1, "the others went out");

    fx.fake.fail_mutations_of(None);
    assert_eq!(send_waiting(&fx).await, None);
    assert_eq!(waiting(&fx).await, 0);
    assert!(all_gone(&fx, &notices).await);
}

#[tokio::test]
async fn undo_before_the_mail_server_heard_leaves_it_in_the_inbox_there_too() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 3).await;
    let run = let_go_of_all(&fx).await;
    undo(&fx, &run).await;
    assert!(all_back(&fx, &notices).await);

    assert_eq!(send_waiting(&fx).await, None);
    assert!(
        !fx.fake.mutations().iter().any(|call| matches!(
            call,
            RecordedMutation::LabelsModified { removed, .. } if !removed.is_empty()
        )),
        "nothing is archived after the undo"
    );
    assert!(all_back(&fx, &notices).await);
}

#[tokio::test]
async fn undo_after_the_mail_server_heard_puts_it_back_there_too() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 3).await;
    let run = let_go_of_all(&fx).await;
    assert_eq!(send_waiting(&fx).await, None);
    let sent = fx.fake.mutations().len();

    undo(&fx, &run).await;
    assert!(all_back(&fx, &notices).await);
    assert_eq!(send_waiting(&fx).await, None);
    let calls = fx.fake.mutations()[sent..].to_vec();
    for notice in &notices {
        assert!(calls.iter().any(|call| matches!(
            call,
            RecordedMutation::LabelsModified { provider_id, added, removed }
                if provider_id == &notice.provider_id
                    && added == &["INBOX".to_string()]
                    && removed.is_empty()
        )));
        assert!(calls.iter().any(|call| matches!(
            call,
            RecordedMutation::ReadSet { provider_id, read: false }
                if provider_id == &notice.provider_id
        )));
    }
}

#[tokio::test]
async fn a_sync_never_brings_back_what_the_mail_server_has_not_heard_about() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 3).await;
    fx.fake.fail_label_changes(true);
    let_go_of_all(&fx).await;

    let provider = fx.state.default_provider();
    let pass = begin_sync_pass(&fx.state, provider, None, SyncStarter::AccountLoop).await;
    for notice in &notices {
        fx.state
            .store
            .set_message_labels(
                &notice.id,
                std::slice::from_ref(&fx.inbox),
                EventSource::Sync,
            )
            .await
            .unwrap();
    }
    let SyncWait::Finished { pass, result } = run_sync_pass(pass, WAIT * 12).await else {
        panic!("the fake sync ends in time");
    };
    finalize_sync_pass(pass, result).await.unwrap();

    assert!(all_gone(&fx, &notices).await);
    assert_eq!(waiting(&fx).await, 3);
}

#[tokio::test]
async fn a_later_change_goes_out_after_the_waiting_one() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 1).await;
    let_go_of_all(&fx).await;
    request(
        &fx,
        Request::Mutation {
            mutation: MutationCommand::SetRead {
                message_ids: vec![notices[0].id.clone()],
                read: false,
            },
            client_correlation_id: None,
        },
    )
    .await;

    assert_eq!(waiting(&fx).await, 0, "the waiting change went first");
    assert!(matches!(
        fx.fake.mutations().last(),
        Some(RecordedMutation::ReadSet { provider_id, read: false })
            if provider_id == &notices[0].provider_id
    ));
    let now = stored(&fx, &notices[0].id).await;
    assert!(!in_inbox(&now));
    assert!(!now.flags.contains(MessageFlags::READ));
}

#[tokio::test]
async fn a_folder_backed_account_moves_the_message_when_the_server_does() {
    let state = folder_copy_state().await;
    let account = state.default_account_id();
    let id = sync_and_get_first_id(&state).await;
    let thread = state
        .store
        .get_envelope(&id)
        .await
        .unwrap()
        .unwrap()
        .thread_id;

    let response = handle_request(
        &state,
        &IpcMessage {
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            expected_workspace: None,
            payload: IpcPayload::Request(Request::SetModeDone {
                thread_ids: vec![thread],
                mode: ModeKindData::Messages,
                dry_run: false,
                todo_ids: Vec::new(),
                sender: None,
            }),
        },
    )
    .await;
    assert!(
        matches!(response.payload, IpcPayload::Response(Response::Ok { .. })),
        "{response:?}"
    );
    assert_eq!(send_waiting_in(&state).await, None);
    assert!(state
        .store
        .queued_pushes(&account, u32::MAX)
        .await
        .unwrap()
        .is_empty());
    let copies = state
        .store
        .list_envelopes_by_account(&account, 20, 0)
        .await
        .unwrap();
    assert_eq!(copies.len(), 1, "one copy after the move: {copies:?}");
    assert!(!in_inbox(&copies[0]), "{copies:?}");
}

pub(super) async fn review_and_archive(
    state: &Arc<AppState>,
    message_id: &mxr_core::MessageId,
) -> mxr_protocol::ArchiveOperationData {
    let ResponseData::ArchiveWorkspace { workspace } =
        crate::handler::archive_recovery::workspace(state)
            .await
            .unwrap()
    else {
        panic!("a workspace");
    };
    let identity = mxr_protocol::ArchiveIdentityData {
        workspace,
        caller_id: uuid::Uuid::now_v7().to_string(),
        operation_id: uuid::Uuid::now_v7().to_string(),
    };
    let mutation = MutationCommand::Archive {
        message_ids: vec![message_id.clone()],
    };
    let ResponseData::ArchiveOperation { operation } =
        crate::handler::archive_recovery::preview(state, &identity, &mutation)
            .await
            .unwrap()
    else {
        panic!("a review");
    };
    crate::handler::archive_recovery::submit(
        state.clone(),
        mxr_protocol::ClientKind::Cli,
        &identity,
        &operation.review_id,
        &mutation,
    )
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let ResponseData::ArchiveOperation { operation } =
                crate::handler::archive_recovery::get(state, &identity)
                    .await
                    .unwrap()
            else {
                panic!("an outcome");
            };
            if !operation.running {
                return operation;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn archive_after_an_undo_stays_archived_on_the_mail_server() {
    let fx = Fixture::new().await;
    let notices = notices(&fx, 1).await;
    let run = let_go_of_all(&fx).await;
    undo(&fx, &run).await;
    assert_eq!(waiting(&fx).await, 1, "the undo has not been sent");

    let outcome = review_and_archive(&fx.state, &notices[0].id).await;
    assert_eq!(
        outcome.items[0].state,
        mxr_protocol::ArchiveItemStateData::Completed
    );
    assert_eq!(send_waiting(&fx).await, None);
    assert!(matches!(
        fx.fake.mutations().last(),
        Some(RecordedMutation::LabelsModified { removed, .. })
            if removed == &["INBOX".to_string()]
    ));
    assert!(!in_inbox(&stored(&fx, &notices[0].id).await));
}

async fn done_since(fx: &Fixture, mail: &[Envelope]) -> Vec<bool> {
    let marks = fx.state.store.mode_done_marks(&fx.account, "messages");
    let marks = marks.await.unwrap();
    mail.iter()
        .map(|message| marks.contains_key(&message.thread_id))
        .collect()
}

#[tokio::test]
async fn an_undo_takes_the_done_off_only_the_mail_that_came_back() {
    undo_part_of_a_done(Fixture::new().await).await;
}

#[tokio::test]
async fn an_undo_in_groups_takes_the_done_off_only_the_mail_that_came_back() {
    let fx = Fixture::new().await;
    fx.fake.group_label_changes(1000);
    undo_part_of_a_done(fx).await;
}

async fn undo_part_of_a_done(fx: Fixture) {
    let mail = notices(&fx, 3).await;
    fx.state
        .store
        .set_message_labels(&mail[2].id, &[], EventSource::User)
        .await
        .unwrap();
    let ResponseData::MutationResult { result } = request(
        &fx,
        Request::Mutation {
            mutation: MutationCommand::Trash {
                message_ids: mail.iter().map(|message| message.id.clone()).collect(),
            },
            client_correlation_id: None,
        },
    )
    .await
    else {
        panic!("expected a mutation result");
    };
    let marks: Vec<_> = mail
        .iter()
        .map(|message| mxr_store::ModeDoneMark {
            account_id: message.account_id.clone(),
            thread_id: message.thread_id.clone(),
            mode: "messages".into(),
            through: mxr_store::DeskDismissal {
                through_date: message.date.timestamp(),
                through_id: *message.id.as_uuid(),
                through_count: 1,
                covered: None,
            },
        })
        .collect();
    fx.state.store.mark_mode_done(&marks).await.unwrap();
    let undo = Request::UndoMutation {
        mutation_id: result.mutation_id.expect("an undo id"),
    };
    let ask = |payload| {
        let message = IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            payload: IpcPayload::Request(payload),
        };
        let state = fx.state.clone();
        async move { handle_request(&state, &message).await.payload }
    };

    fx.fake.fail_mutations_of(Some(&mail[1].provider_id));
    let partly = ask(undo.clone()).await;
    let IpcPayload::Response(Response::Error { message, .. }) = partly else {
        panic!("one message was refused: {partly:?}");
    };
    assert!(
        message.contains("restored 2, 1 failed and can be retried"),
        "{message}"
    );
    assert_eq!(done_since(&fx, &mail).await, [false, true, true]);

    fx.fake.fail_mutations_of(None);
    let IpcPayload::Response(Response::Ok { .. }) = ask(undo).await else {
        panic!("the rest should come back");
    };
    assert!(in_inbox(&stored(&fx, &mail[1].id).await));
    assert_eq!(done_since(&fx, &mail).await, [false, false, true]);
}
