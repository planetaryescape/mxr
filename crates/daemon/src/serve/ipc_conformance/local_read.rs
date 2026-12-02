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
