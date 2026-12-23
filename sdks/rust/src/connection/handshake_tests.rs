#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests fail directly on unexpected protocol frames"
)]
use super::*;
use mxr_transport::{MemoryConnector, MemoryTransport, ServerTransport};
use tokio::net::UnixListener;

struct Pipelined(MemoryConnector);

#[async_trait::async_trait]
impl Connector for Pipelined {
    async fn connect(&self) -> mxr_transport::Result<BoxedIo> {
        self.0.connect().await
    }
    fn describe(&self) -> String {
        self.0.describe()
    }
    fn pipelines_declaration(&self) -> bool {
        true
    }
}

fn reply(id: u64, response: Response) -> IpcMessage {
    IpcMessage {
        expected_workspace: None,
        id,
        source: ClientKind::Daemon,
        payload: IpcPayload::Response(response),
    }
}

fn identity_reply(id: u64) -> IpcMessage {
    reply(
        id,
        Response::Ok {
            data: ResponseData::DaemonIdentity {
                protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
                daemon_version: env!("CARGO_PKG_VERSION").into(),
                daemon_build_id: current_daemon_build_id(),
                daemon_pid: 42,
            },
        },
    )
}

#[tokio::test]
async fn pipelined_declaration_sends_the_first_request_before_the_ack() {
    let transport = MemoryTransport::new();
    let mut listener = transport.bind().await.unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        let declaration = framed.next().await.unwrap().unwrap();
        assert!(matches!(
            declaration.payload,
            IpcPayload::Request(Request::DeclareClient { .. })
        ));
        let request = framed.next().await.unwrap().unwrap();
        assert!(matches!(
            request.payload,
            IpcPayload::Request(Request::Ping)
        ));
        framed
            .send(reply(
                declaration.id,
                Response::Ok {
                    data: ResponseData::Ack,
                },
            ))
            .await
            .unwrap();
        framed
            .send(reply(
                request.id,
                Response::Ok {
                    data: ResponseData::Pong,
                },
            ))
            .await
            .unwrap();
    });

    let mut connection =
        IpcConnection::connect_with(&Pipelined(transport.connector()), ClientKind::Cli)
            .await
            .unwrap();
    assert!(matches!(
        connection.request(Request::Ping).await.unwrap(),
        ResponseData::Pong
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn pipelined_declaration_refusal_fails_the_first_request() {
    let transport = MemoryTransport::new();
    let mut listener = transport.bind().await.unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        let declaration = framed.next().await.unwrap().unwrap();
        framed
            .send(reply(
                declaration.id,
                Response::error_kinded("agents need a profile", IpcErrorKind::Policy),
            ))
            .await
            .unwrap();
    });

    let mut connection =
        IpcConnection::connect_with(&Pipelined(transport.connector()), ClientKind::Agent)
            .await
            .unwrap();
    match connection.request(Request::Ping).await {
        Err(ClientError::Daemon { kind, .. }) => assert_eq!(kind, IpcErrorKind::Policy),
        other => panic!("declaration refusal was not surfaced: {other:?}"),
    }
    server.await.unwrap();
}

#[tokio::test]
async fn supervised_connection_reads_identity_without_a_status_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("mxr.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut framed = Framed::new(stream, IpcCodec::new());
        crate::connection::tests::accept_declaration(&mut framed).await;
        let request = framed.next().await.unwrap().unwrap();
        assert!(
            matches!(
                request.payload,
                IpcPayload::Request(Request::GetDaemonIdentity)
            ),
            "expected an identity probe, got {:?}",
            request.payload
        );
        framed.send(identity_reply(request.id)).await.unwrap();
    });

    IpcConnection::connect_supervised(&sock, ClientKind::Web)
        .await
        .unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn identity_falls_back_to_status_when_the_daemon_predates_it() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("mxr.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            crate::connection::tests::accept_declaration(&mut framed).await;
            let request = framed.next().await.unwrap().unwrap();
            match request.payload {
                IpcPayload::Request(Request::GetDaemonIdentity) => drop(framed),
                IpcPayload::Request(Request::GetStatus) => {
                    let status = serde_json::from_value(serde_json::json!({
                        "kind": "Status",
                        "uptime_secs": 0,
                        "accounts": [],
                        "total_messages": 0,
                        "daemon_pid": 7,
                        "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
                        "daemon_version": "0.0.1",
                        "daemon_build_id": "older-build",
                    }))
                    .unwrap();
                    framed
                        .send(reply(request.id, Response::Ok { data: status }))
                        .await
                        .unwrap();
                }
                other => panic!("unexpected request {other:?}"),
            }
        }
    });

    let (_, identity) = IpcConnection::connect_with_identity(&sock, ClientKind::Cli)
        .await
        .unwrap();
    assert_eq!(
        identity,
        Some(DaemonIdentity {
            protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
            daemon_version: Some("0.0.1".into()),
            daemon_build_id: Some("older-build".into()),
            daemon_pid: Some(7),
        })
    );
    server.await.unwrap();
}
