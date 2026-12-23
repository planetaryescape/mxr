use super::*;
use mxr_core::types::UnsubscribeMethod;
use mxr_protocol::{IpcMessage, IpcPayload, Response, UnsubscribePurgeStatusData};

const PAGE: &str = "https://lists.example.com/leave?token=abc";

async fn linked_sender(method: UnsubscribeMethod) -> (Arc<AppState>, Vec<MessageId>) {
    let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
    state
        .sync_engine
        .sync_account(state.default_provider().as_ref())
        .await
        .unwrap();
    let state = Arc::new(state);
    let ids = match remote_free_purge(&state, true, true, None).await {
        Response::Ok {
            data: ResponseData::UnsubscribePurgeResult { result },
        } => result.message_ids,
        other => panic!("expected a preview, got {other:?}"),
    };
    assert!(!ids.is_empty());
    for id in &ids {
        let mut envelope = state.store.get_envelope(id).await.unwrap().unwrap();
        envelope.unsubscribe = method.clone();
        state.store.upsert_envelope(&envelope).await.unwrap();
    }
    (state, ids)
}

fn purge_request(dry_run: bool, archive: bool, token: Option<String>, state: &AppState) -> Request {
    if dry_run {
        Request::UnsubscribePurge {
            address: "alice@work.com".into(),
            account_id: state.default_account_id_opt(),
            dry_run: true,
            archive_on_no_method: false,
            preview_token: None,
        }
    } else {
        Request::CommitUnsubscribePreview {
            address: "alice@work.com".into(),
            account_id: state.default_account_id_opt(),
            archive,
            archive_on_no_method: false,
            preview_token: token.unwrap_or_default(),
        }
    }
}

async fn remote_free_purge(
    state: &Arc<AppState>,
    dry_run: bool,
    archive: bool,
    token: Option<String>,
) -> Response {
    local(state, purge_request(dry_run, archive, token, state)).await
}

async fn local(state: &Arc<AppState>, request: Request) -> Response {
    let message = IpcMessage {
        expected_workspace: None,
        id: 1,
        source: mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(request),
    };
    match crate::handler::handle_request(state, &message)
        .await
        .payload
    {
        IpcPayload::Response(response) => response,
        other => panic!("expected a response, got {other:?}"),
    }
}

fn purge_result(data: ResponseData) -> mxr_protocol::UnsubscribePurgeResultData {
    match data {
        ResponseData::UnsubscribePurgeResult { result } => result,
        other => panic!("expected an unsubscribe result, got {other:?}"),
    }
}

#[tokio::test]
async fn a_remote_caller_gets_the_unsubscribe_page_and_the_host_opens_no_browser() {
    for method in [
        UnsubscribeMethod::HttpLink { url: PAGE.into() },
        UnsubscribeMethod::BodyLink { url: PAGE.into() },
    ] {
        let (state, ids) = linked_sender(method).await;
        let (client_id, mail) = workflow_client(
            &state,
            &[RemoteCapability::MailRead, RemoteCapability::MailTriage],
        )
        .await;
        let request = Request::Unsubscribe {
            message_id: ids[0].clone(),
        };
        let (responses, opened) = crate::unsubscribe::with_recorded_browser_opens(async {
            let first = remote::read(&state, &client_id, &mail, &request).await;
            let second = remote::read(&state, &client_id, &mail, &request).await;
            (first, second)
        })
        .await;
        assert!(opened.is_empty(), "the host opened {opened:?}");
        for response in [responses.0, responses.1] {
            assert!(
                matches!(&response, Ok(ResponseData::UnsubscribePage { url }) if url == PAGE),
                "{response:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_host_local_caller_still_has_the_host_open_the_page() {
    let (state, ids) = linked_sender(UnsubscribeMethod::HttpLink { url: PAGE.into() }).await;
    let (response, opened) = crate::unsubscribe::with_recorded_browser_opens(local(
        &state,
        Request::Unsubscribe {
            message_id: ids[0].clone(),
        },
    ))
    .await;
    assert_eq!(opened, vec![PAGE.to_owned()]);
    assert!(
        matches!(&response, Response::Error { code, .. } if code == "unsubscribe_opened_in_browser"),
        "{response:?}"
    );

    let preview = match local(&state, purge_request(true, true, None, &state)).await {
        Response::Ok { data } => purge_result(data),
        other => panic!("expected a preview, got {other:?}"),
    };
    assert_eq!(preview.open_url, None);
}

#[tokio::test]
async fn a_remote_commit_archives_the_preview_and_returns_the_page_to_open() {
    let (state, ids) = linked_sender(UnsubscribeMethod::BodyLink { url: PAGE.into() }).await;
    let (client_id, mail) = workflow_client(
        &state,
        &[RemoteCapability::MailRead, RemoteCapability::MailTriage],
    )
    .await;
    let ((preview, result), opened) = crate::unsubscribe::with_recorded_browser_opens(async {
        let preview = purge_result(
            remote::read(
                &state,
                &client_id,
                &mail,
                &purge_request(true, true, None, &state),
            )
            .await
            .unwrap(),
        );
        let result = purge_result(
            remote::read(
                &state,
                &client_id,
                &mail,
                &purge_request(false, true, preview.preview_token.clone(), &state),
            )
            .await
            .unwrap(),
        );
        (preview, result)
    })
    .await;
    assert!(opened.is_empty(), "the host opened {opened:?}");
    assert_eq!(preview.status, UnsubscribePurgeStatusData::Preview);
    assert_eq!(preview.open_url.as_deref(), Some(PAGE));
    assert_eq!(result.status, UnsubscribePurgeStatusData::OpenPage);
    assert_eq!(result.open_url.as_deref(), Some(PAGE));
    assert_eq!(result.error, None);
    assert_eq!(result.message_ids, preview.message_ids);
    assert_eq!(result.archived_count as usize, ids.len());
    assert!(result.mutation_id.is_some());
}

#[tokio::test]
async fn a_remote_caller_is_refused_a_page_on_a_private_network_and_nothing_opens() {
    let (state, ids) = linked_sender(UnsubscribeMethod::HttpLink {
        url: "http://192.168.1.10/leave".into(),
    })
    .await;
    let (client_id, mail) = workflow_client(
        &state,
        &[RemoteCapability::MailRead, RemoteCapability::MailTriage],
    )
    .await;
    let ((single, purge), opened) = crate::unsubscribe::with_recorded_browser_opens(async {
        let single = remote::read(
            &state,
            &client_id,
            &mail,
            &Request::Unsubscribe {
                message_id: ids[0].clone(),
            },
        )
        .await;
        let preview = purge_result(
            remote::read(
                &state,
                &client_id,
                &mail,
                &purge_request(true, false, None, &state),
            )
            .await
            .unwrap(),
        );
        let purge = purge_result(
            remote::read(
                &state,
                &client_id,
                &mail,
                &purge_request(false, false, preview.preview_token.clone(), &state),
            )
            .await
            .unwrap(),
        );
        assert_eq!(preview.open_url, None);
        (single, purge)
    })
    .await;
    assert!(opened.is_empty(), "the host opened {opened:?}");
    let response = single
        .expect_err("a private page is refused")
        .into_response();
    assert!(
        matches!(&response, Response::Error { message, .. } if !message.contains("192.168")),
        "{response:?}"
    );
    assert_eq!(purge.status, UnsubscribePurgeStatusData::Failed);
    assert_eq!(purge.open_url, None);
    let reason = purge.error.unwrap_or_default();
    assert!(reason.contains("private or local network"), "{reason}");
    assert!(!reason.contains("192.168"), "{reason}");
}

#[tokio::test]
async fn the_sender_count_covers_mail_outside_the_inbox_and_the_archive_step_acts_on_exactly_it() {
    let (state, ids) = linked_sender(UnsubscribeMethod::None).await;
    assert!(
        ids.len() > 1,
        "the fixture needs mail in and out of the inbox"
    );
    let archived_first = local(
        &state,
        Request::Mutation {
            mutation: mxr_protocol::MutationCommand::ReadAndArchive {
                message_ids: vec![ids[0].clone()],
            },
            client_correlation_id: None,
        },
    )
    .await;
    assert!(
        matches!(archived_first, Response::Ok { .. }),
        "{archived_first:?}"
    );
    let in_inbox = |envelope: mxr_core::types::Envelope| {
        envelope
            .label_provider_ids
            .iter()
            .any(|label| label == "INBOX")
    };
    assert!(!in_inbox(
        state.store.get_envelope(&ids[0]).await.unwrap().unwrap()
    ));
    assert!(in_inbox(
        state.store.get_envelope(&ids[1]).await.unwrap().unwrap()
    ));

    let preview = match local(&state, purge_request(true, true, None, &state)).await {
        Response::Ok { data } => purge_result(data),
        other => panic!("expected a preview, got {other:?}"),
    };
    assert_eq!(preview.message_count as usize, ids.len());
    assert!(preview.message_ids.contains(&ids[0]));

    let result = match local(
        &state,
        Request::CommitUnsubscribePreview {
            address: "alice@work.com".into(),
            account_id: state.default_account_id_opt(),
            archive: true,
            archive_on_no_method: true,
            preview_token: preview.preview_token.clone().unwrap_or_default(),
        },
    )
    .await
    {
        Response::Ok { data } => purge_result(data),
        other => panic!("expected a result, got {other:?}"),
    };
    assert_eq!(result.status, UnsubscribePurgeStatusData::ArchiveOnly);
    assert_eq!(result.message_ids, preview.message_ids);
    assert_eq!(result.message_count, preview.message_count);
    assert_eq!(result.archived_count, preview.message_count);
}
