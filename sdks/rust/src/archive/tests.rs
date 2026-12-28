#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests unwrap fixtures and reject unexpected mock requests"
)]
use super::*;
#[test]
fn caller_survives_restart_and_operations_do_not_overwrite_each_other() {
    let temp = tempfile::tempdir().unwrap();
    let first = ArchiveJournal::new(temp.path()).unwrap();
    let id = first.caller_id().unwrap();
    assert_eq!(
        ArchiveJournal::new(temp.path())
            .unwrap()
            .caller_id()
            .unwrap(),
        id
    );
    let workspace = ArchiveWorkspaceData {
        workspace_id: uuid::Uuid::now_v7().to_string(),
        recovery_generation: uuid::Uuid::now_v7().to_string(),
    };
    for _ in 0..2 {
        let operation = ArchiveOperationData {
            identity: first.identity(workspace.clone()).unwrap(),
            review_id: uuid::Uuid::now_v7().to_string(),
            mutation_id: uuid::Uuid::now_v7().to_string(),
            accepted: false,
            undo_available: false,
            running: false,
            stop_requested: false,
            started_at: 1,
            items: vec![],
        };
        first.retain(&operation).unwrap();
        assert_eq!(
            first.load(&operation.identity.operation_id).unwrap(),
            operation
        );
    }
    assert_eq!(first.list().unwrap().len(), 2);
    assert!(first.load("../escape").is_err());
}

#[tokio::test]
async fn submission_response_loss_retains_exact_review_for_reconnected_query() {
    use futures::{SinkExt, StreamExt};
    use mxr_protocol::{ClientKind, IpcCodec, IpcMessage, IpcPayload, Response};
    use tokio::net::UnixListener;
    use tokio_util::codec::Framed;
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("archive.sock");
    let journal = ArchiveJournal::new(temp.path()).unwrap();
    let journal_root = temp.path().to_path_buf();
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let workspace = ArchiveWorkspaceData {
            workspace_id: uuid::Uuid::now_v7().to_string(),
            recovery_generation: uuid::Uuid::now_v7().to_string(),
        };
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        crate::connection::tests::accept_declaration(&mut framed).await;
        let mut retained = None;
        while let Some(frame) = framed.next().await {
            let frame = frame.unwrap();
            let IpcPayload::Request(request) = frame.payload else {
                panic!("request");
            };
            let response = match request {
                    Request::GetStatus => serde_json::from_value(serde_json::json!({"kind":"Status","archive_recovery_supported":true,"uptime_secs":0,"accounts":[],"total_messages":0})).unwrap(),
                    Request::GetArchiveWorkspace => ResponseData::ArchiveWorkspace { workspace: workspace.clone() },
                    Request::PreviewArchive { identity, .. } => {
                        let operation = ArchiveOperationData { identity, review_id: uuid::Uuid::now_v7().to_string(), mutation_id: uuid::Uuid::now_v7().to_string(), accepted: false, undo_available: false, running: false, stop_requested: false, started_at: 1, items: vec![] };
                        retained = Some(operation.clone());
                        ResponseData::ArchiveOperation { operation }
                    }
                    Request::SubmitArchive { identity, review_id, .. } => {
                        let operation = retained.as_ref().unwrap();
                        let on_disk = ArchiveJournal::new(&journal_root).unwrap().load(&identity.operation_id).unwrap();
                        assert_eq!(on_disk.identity, identity);
                        assert_eq!(on_disk.review_id, review_id);
                        assert_eq!(operation.identity, identity);
                        break;
                    }
                    _ => panic!("unexpected request"),
                };
            framed
                .send(IpcMessage {
                    expected_workspace: None,
                    id: frame.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(Response::Ok { data: response }),
                })
                .await
                .unwrap();
        }
        drop(framed);
        let mut operation = retained.unwrap();
        operation.accepted = true;
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        crate::connection::tests::accept_declaration(&mut framed).await;
        for _ in 0..2 {
            let frame = framed.next().await.unwrap().unwrap();
            let response = match frame.payload {
                    IpcPayload::Request(Request::GetStatus) => serde_json::from_value(serde_json::json!({"kind":"Status","archive_recovery_supported":true,"uptime_secs":0,"accounts":[],"total_messages":0})).unwrap(),
                    IpcPayload::Request(Request::GetArchiveOperation { identity }) => { assert_eq!(identity, operation.identity); ResponseData::ArchiveOperation { operation: operation.clone() } },
                    _ => panic!("reconnection must query original identity"),
                };
            framed
                .send(IpcMessage {
                    expected_workspace: None,
                    id: frame.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(Response::Ok { data: response }),
                })
                .await
                .unwrap();
        }
    });
    let mut client = IpcConnection::connect(&socket, ClientKind::Cli)
        .await
        .unwrap();
    let reviewed = client
        .preview_archive(
            &journal,
            MutationCommand::Archive {
                message_ids: vec![],
            },
        )
        .await
        .unwrap();
    assert!(client.submit_archive(&journal, &reviewed).await.is_err());
    assert_eq!(
        journal
            .load(&reviewed.identity.operation_id)
            .unwrap()
            .identity,
        reviewed.identity
    );
    let mut reconnected = IpcConnection::connect(&socket, ClientKind::Cli)
        .await
        .unwrap();
    let recovered = reconnected
        .wait_archive(reviewed.identity.clone())
        .await
        .unwrap();
    assert_eq!(recovered.identity, reviewed.identity);
    assert!(recovered.accepted);
    server.await.unwrap();
}

#[tokio::test]
async fn v068_status_fixture_refuses_archive_submission_without_capability() {
    use futures::{SinkExt, StreamExt};
    use mxr_protocol::{ClientKind, IpcCodec, IpcMessage, IpcPayload, Response};
    use tokio::net::UnixListener;
    use tokio_util::codec::Framed;
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("legacy.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        crate::connection::tests::accept_declaration(&mut framed).await;
        let frame = framed.next().await.unwrap().unwrap();
        assert!(matches!(
            frame.payload,
            IpcPayload::Request(Request::GetStatus)
        ));
        let status = serde_json::from_value(serde_json::json!({"kind":"Status","draft_revision_supported":true,"send_outcome_supported":true,"uptime_secs":0,"accounts":[],"total_messages":0})).unwrap();
        framed
            .send(IpcMessage {
                expected_workspace: None,
                id: frame.id,
                source: ClientKind::Daemon,
                payload: IpcPayload::Response(Response::Ok { data: status }),
            })
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), framed.next())
                .await
                .is_err()
        );
    });
    let mut client = IpcConnection::connect(&socket, ClientKind::Cli)
        .await
        .unwrap();
    let response = client.request(Request::GetArchiveWorkspace).await;
    assert!(matches!(
        response,
        Err(ClientError::Daemon {
            kind: mxr_protocol::IpcErrorKind::Unsupported,
            ..
        })
    ));
    server.await.unwrap();
}
