//! A connection limited by `RestrictToLocalReads` refuses everything but
//! strict local reads, and nothing lifts the limit.
use super::*;
use mxr_core::types::{ExportFormat, SearchMode};
use mxr_protocol::{
    AssistantViewContextData, IpcErrorKind, MutationCommand, SearchAggregationGroupBy,
};

fn search(mode: Option<SearchMode>) -> Request {
    Request::Search {
        query: "invoice".into(),
        limit: 10,
        offset: 0,
        account_id: None,
        mode,
        sort: None,
        explain: false,
        limit_from_config: false,
    }
}

fn export() -> Request {
    Request::ExportSearch {
        query: "invoice".into(),
        account_id: None,
        format: ExportFormat::Json,
    }
}

fn refused_requests() -> Vec<(&'static str, Request)> {
    vec![
        (
            "a mail mutation",
            Request::Mutation {
                mutation: MutationCommand::Archive {
                    message_ids: Vec::new(),
                },
                client_correlation_id: None,
            },
        ),
        (
            "a sync",
            Request::SyncNow {
                account_id: None,
                background: true,
            },
        ),
        (
            "an assistant call",
            Request::AssistantSend {
                conversation_id: None,
                message: "what is new?".into(),
                context: AssistantViewContextData::default(),
            },
        ),
        ("an export", export()),
        (
            "gist generation",
            Request::GetThreadGists {
                thread_ids: Vec::new(),
                generate: true,
                automated: false,
            },
        ),
        ("a semantic search", search(Some(SearchMode::Semantic))),
        ("a search in the configured mode", search(None)),
        (
            "a count in the configured mode",
            Request::Count {
                query: "invoice".into(),
                account_id: None,
                mode: None,
            },
        ),
        (
            "a semantic count",
            Request::Count {
                query: "invoice".into(),
                account_id: None,
                mode: Some(SearchMode::Semantic),
            },
        ),
        (
            "a semantic search aggregation",
            Request::SearchAggregation {
                query: "invoice".into(),
                account_id: None,
                mode: Some(SearchMode::Semantic),
                group_by: SearchAggregationGroupBy::From,
                limit: None,
            },
        ),
        (
            "a search aggregation in the configured mode",
            Request::SearchAggregation {
                query: "invoice".into(),
                account_id: None,
                mode: None,
                group_by: SearchAggregationGroupBy::From,
                limit: None,
            },
        ),
        ("daemon shutdown", Request::Shutdown),
    ]
}

fn allowed_requests() -> Vec<Request> {
    vec![
        Request::Ping,
        Request::GetStatus,
        Request::GetDaemonIdentity,
        Request::GetArrivals {
            account_id: None,
            mark_seen: false,
            since: None,
        },
        Request::GetTodoRunway {
            account_id: None,
            mark_seen: true,
        },
        Request::GetDesk {
            account_id: None,
            lane_limit: 5,
        },
        Request::GetThreadGists {
            thread_ids: Vec::new(),
            generate: false,
            automated: false,
        },
        search(Some(SearchMode::Lexical)),
    ]
}

async fn restrict(served: &mut Served) {
    served.send(1, Request::RestrictToLocalReads).await;
    assert!(matches!(
        served.recv_response(1).await.payload,
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Ack
        })
    ));
}

#[tokio::test]
async fn a_local_read_connection_refuses_every_request_that_is_not_a_strict_read() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (hot, bulk) = lanes();
    let h = DuplexHarness::start().await;
    let mut served = serve(&h, state.clone(), hot, bulk).await;
    restrict(&mut served).await;

    let mut id = 10;
    for (what, req) in refused_requests() {
        id += 1;
        served.send(id, req).await;
        match served.recv_response(id).await.payload {
            IpcPayload::Response(Response::Error { message, kind, .. }) => {
                assert_eq!(kind, IpcErrorKind::Policy, "{what}: {message}");
                assert!(
                    message.contains("limited to local reads"),
                    "{what}: {message}"
                );
            }
            other => panic!("{what} must be refused, got {other:?}"),
        }
    }

    for req in allowed_requests() {
        id += 1;
        served.send(id, req.clone()).await;
        let payload = served.recv_response(id).await.payload;
        assert!(
            matches!(payload, IpcPayload::Response(Response::Ok { .. })),
            "{req:?} must run on a local-read connection, got {payload:?}"
        );
    }

    finish(&state, served).await;
}

#[tokio::test]
async fn the_local_read_limit_holds_for_the_whole_connection() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (hot, bulk) = lanes();
    let h = DuplexHarness::start().await;
    let mut served = serve(&h, state.clone(), hot, bulk).await;
    restrict(&mut served).await;
    restrict(&mut served).await;

    served.send(2, export()).await;
    assert!(matches!(
        served.recv_response(2).await.payload,
        IpcPayload::Response(Response::Error {
            kind: IpcErrorKind::Policy,
            ..
        })
    ));

    finish(&state, served).await;
}

#[tokio::test]
async fn an_unrestricted_connection_still_runs_the_requests_local_read_refuses() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (hot, bulk) = lanes();
    let h = DuplexHarness::start().await;
    let mut served = serve(&h, state.clone(), hot, bulk).await;

    served.send(2, export()).await;
    let payload = served.recv_response(2).await.payload;
    assert!(
        matches!(payload, IpcPayload::Response(Response::Ok { .. })),
        "export must run without the limit, got {payload:?}"
    );

    finish(&state, served).await;
}

async fn paired_client_with_every_grant(state: &AppState) -> (String, mxr_core::RemoteSecret) {
    use mxr_core::{RemoteCapability, RemoteSecret};
    use sha2::{Digest, Sha256};
    let verifier = |secret: &RemoteSecret| {
        RemoteSecret::new(base16ct::lower::encode_string(&Sha256::digest(
            secret.expose().as_bytes(),
        )))
    };
    let now = chrono::Utc::now().timestamp();
    let mail = RemoteSecret::new("e".repeat(64));
    let cleanup = RemoteSecret::new("f".repeat(64));
    let pairing = state
        .store
        .start_remote_pairing(
            "local-read test",
            &[
                RemoteCapability::MailRead,
                RemoteCapability::MailSend,
                RemoteCapability::MailTriage,
                RemoteCapability::MailAi,
            ],
            &verifier(&mail),
            &verifier(&cleanup),
            now,
        )
        .await
        .unwrap();
    state
        .store
        .approve_remote_pairing(&pairing.request_id, false, now)
        .await
        .unwrap();
    let client = state
        .store
        .claim_remote_pairing(&pairing.request_id, &mail, &cleanup, now)
        .await
        .unwrap();
    (client.client_id, mail)
}

fn through_gateway(client: &(String, mxr_core::RemoteSecret), request: Request) -> Request {
    Request::RemoteRead {
        expected_workspace: None,
        client_id: client.0.clone(),
        mail_secret: client.1.clone(),
        request: Box::new(request),
    }
}

fn refusal_text(payload: &IpcPayload) -> Option<&str> {
    match payload {
        IpcPayload::Response(Response::Error { message, .. }) => Some(message),
        _ => None,
    }
}

#[tokio::test]
async fn the_host_limits_a_paired_local_read_client_whatever_its_grants() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let client = paired_client_with_every_grant(&state).await;
    let (hot, bulk) = lanes();
    let h = DuplexHarness::start().await;
    let mut served = serve(&h, state.clone(), hot, bulk).await;

    served
        .send(1, through_gateway(&client, Request::RestrictToLocalReads))
        .await;
    assert!(matches!(
        served.recv_response(1).await.payload,
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Ack
        })
    ));

    let mut id = 10;
    for (what, req) in refused_requests() {
        id += 1;
        served.send(id, through_gateway(&client, req)).await;
        match served.recv_response(id).await.payload {
            IpcPayload::Response(Response::Error {
                message,
                kind: error_kind,
                ..
            }) => {
                assert_eq!(error_kind, IpcErrorKind::Policy, "{what}: {message}");
                assert!(
                    message.contains("limited to local reads")
                        && !message.contains("`remote_read`"),
                    "{what}: {message}"
                );
            }
            other => panic!("{what} must be refused by the host, got {other:?}"),
        }
    }

    let mut reads = allowed_requests();
    reads.push(Request::GetNow { account_id: None });
    reads.push(Request::GetRemoteReady);
    for req in reads {
        id += 1;
        served.send(id, through_gateway(&client, req.clone())).await;
        let payload = served.recv_response(id).await.payload;
        assert!(
            !refusal_text(&payload)
                .is_some_and(|message| message.contains("limited to local reads")),
            "{req:?} must pass the host's local-read limit, got {payload:?}"
        );
        if !matches!(req, Request::GetRemoteReady) {
            assert!(
                matches!(payload, IpcPayload::Response(Response::Ok { .. })),
                "{req:?} must run for a paired local-read client, got {payload:?}"
            );
        }
    }

    finish(&state, served).await;
}

#[tokio::test]
async fn an_unrestricted_paired_connection_keeps_what_its_grants_allow() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let client = paired_client_with_every_grant(&state).await;
    let (hot, bulk) = lanes();
    let h = DuplexHarness::start().await;
    let mut served = serve(&h, state.clone(), hot, bulk).await;

    let granted = refused_requests()
        .into_iter()
        .filter(|(what, _)| matches!(*what, "a mail mutation" | "a sync" | "an assistant call"));
    for (id, (what, req)) in (2..).zip(granted) {
        served.send(id, through_gateway(&client, req)).await;
        let payload = served.recv_response(id).await.payload;
        match (what, &payload) {
            ("an assistant call", IpcPayload::Response(Response::Error { code, kind, .. })) => {
                assert!(
                    code != "remote_authority_denied" && *kind != IpcErrorKind::Policy,
                    "{what} must pass the grant check and fail only for lack of a model, got {payload:?}"
                );
            }
            _ => assert!(
                matches!(payload, IpcPayload::Response(Response::Ok { .. })),
                "{what} must run for a paired connection with its grant, got {payload:?}"
            ),
        }
    }

    finish(&state, served).await;
}
