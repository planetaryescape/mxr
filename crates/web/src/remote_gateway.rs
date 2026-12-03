//! Dedicated native-client gateway. No bootstrap, filesystem or administration routes.
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use futures::{SinkExt, StreamExt};
use mxr_client::IpcConnection;
use mxr_core::RemoteSecret;
use mxr_protocol::{
    ClientKind, IpcCodec, IpcMessage, IpcPayload, RemoteRequest, Request, Response,
};
use std::path::PathBuf;
use tokio_util::{
    bytes::BytesMut,
    codec::{Decoder, Encoder},
};

const LIMIT: usize = 16 * 1024 * 1024 + 4;
#[cfg(not(test))]
const REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(110);
#[cfg(test)]
const REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_millis(300);

enum Relayed {
    Answered(Response),
    TimedOut(Response),
}

pub fn router(socket: PathBuf) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/remote/pairings", post(pairing))
        .route("/api/v1/remote/self/deregister", post(cleanup))
        .route("/api/v1/remote/ipc", get(upgrade))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024))
        .with_state(socket)
}

async fn call(socket: &std::path::Path, request: Request) -> Result<Response, StatusCode> {
    let mut connection = IpcConnection::connect_supervised(socket, ClientKind::Web)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    connection
        .request_response(request, |_| {}, Some(std::time::Duration::from_secs(10)))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

async fn pairing(
    State(socket): State<PathBuf>,
    Json(request): Json<RemoteRequest>,
) -> Result<Json<Response>, StatusCode> {
    if !matches!(
        request,
        RemoteRequest::StartPairing { .. } | RemoteRequest::ClaimPairing { .. }
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    public_response(call(&socket, Request::RemoteAuthority { request }).await?)
}

async fn cleanup(
    State(socket): State<PathBuf>,
    Json(request): Json<RemoteRequest>,
) -> Result<Json<Response>, StatusCode> {
    if !matches!(
        request,
        RemoteRequest::Cleanup { .. } | RemoteRequest::AbandonPairing { .. }
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    public_response(call(&socket, Request::RemoteAuthority { request }).await?)
}

fn public_response(response: Response) -> Result<Json<Response>, StatusCode> {
    match response {
        Response::Ok { .. } => Ok(Json(response)),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn upgrade(
    State(socket): State<PathBuf>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    if headers.contains_key("origin") {
        return Err(StatusCode::FORBIDDEN);
    }
    let proof = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let (id, secret) = proof.split_once(':').ok_or(StatusCode::UNAUTHORIZED)?;
    if id.is_empty()
        || secret.len() != 64
        || !secret
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = id.to_owned();
    let secret = RemoteSecret::new(secret.to_owned());
    let _ = public_response(
        call(
            &socket,
            Request::RemoteRead {
                expected_workspace: None,
                client_id: id.clone(),
                mail_secret: secret.clone(),
                request: Box::new(Request::GetRemoteReady),
            },
        )
        .await?,
    )?;
    let mut response = ws
        .max_message_size(LIMIT)
        .max_frame_size(LIMIT)
        .on_upgrade(move |ws| session(ws, socket, id, secret))
        .into_response();
    response.headers_mut().insert(
        mxr_client::DECLARATION_PIPELINING_HEADER,
        axum::http::HeaderValue::from_static("1"),
    );
    Ok(response)
}

async fn session(mut ws: WebSocket, socket: PathBuf, id: String, secret: RemoteSecret) {
    let mut connection: Option<IpcConnection> = None;
    let mut declared_kind = None;
    let setup_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut bytes = BytesMut::new();
    let mut codec = IpcCodec::new();

    while connection.is_none() {
        let message = match tokio::time::timeout_at(setup_deadline, ws.next()).await {
            Ok(Some(Ok(m))) => m,
            _ => return,
        };
        match message {
            Message::Binary(data) => {
                let mut offset = 0;
                while offset < data.len() {
                    let size = (LIMIT - bytes.len()).min(data.len() - offset);
                    if size == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&data[offset..offset + size]);
                    offset += size;
                    let frame = match codec.decode(&mut bytes) {
                        Ok(Some(frame)) => frame,
                        Ok(None) => continue,
                        Err(_) => return,
                    };
                    let IpcPayload::Request(request) = frame.payload else {
                        return;
                    };
                    let Request::DeclareClient {
                        kind,
                        protocol_version,
                    } = request
                    else {
                        return;
                    };
                    if kind != frame.source
                        || protocol_version != mxr_protocol::IPC_PROTOCOL_VERSION
                    {
                        return;
                    }
                    match tokio::time::timeout_at(
                        setup_deadline,
                        IpcConnection::connect_supervised(&socket, kind),
                    )
                    .await
                    {
                        Ok(Ok(opened)) => {
                            connection = Some(opened);
                            declared_kind = Some(kind);
                            if !send_frame(
                                &mut ws,
                                &mut codec,
                                frame.id,
                                IpcPayload::Response(Response::Ok {
                                    data: mxr_protocol::ResponseData::Ack,
                                }),
                            )
                            .await
                            {
                                return;
                            }
                            break;
                        }
                        Ok(Err(mxr_client::ClientError::Daemon {
                            kind: mxr_protocol::IpcErrorKind::Policy,
                            ..
                        })) => {
                            let _ = send_frame(
                                &mut ws,
                                &mut codec,
                                frame.id,
                                IpcPayload::Response(Response::error_kinded(
                                    format!(
                                        "{} clients require [agents.profiles.{}] on the daemon host; configure that profile and reconnect",
                                        kind.as_str(),
                                        kind.as_str()
                                    ),
                                    mxr_protocol::IpcErrorKind::Policy,
                                )),
                            )
                            .await;
                            return;
                        }
                        _ => {
                            let _ = send_frame(
                                &mut ws,
                                &mut codec,
                                frame.id,
                                IpcPayload::Response(Response::error_kinded(
                                    "Client declaration failed; check host availability and matching mxr protocol versions",
                                    mxr_protocol::IpcErrorKind::Unsupported,
                                )),
                            )
                            .await;
                            return;
                        }
                    }
                }
            }
            Message::Ping(data) => {
                if ws.send(Message::Pong(data)).await.is_err() {
                    return;
                }
            }
            Message::Pong(_) => (),
            _ => return,
        }
    }

    let Some(mut connection) = connection else {
        return;
    };
    let declared_kind = declared_kind.unwrap_or(ClientKind::Web);
    let session_id = uuid::Uuid::now_v7().to_string();
    let surface = match declared_kind {
        ClientKind::Cli => "cli",
        ClientKind::Tui => "tui",
        ClientKind::Mcp => "mcp",
        ClientKind::Agent => "agent",
        _ => "web",
    };
    let session = Session {
        socket: &socket,
        id: &id,
        secret: &secret,
        session_id: &session_id,
        surface,
        declared_kind,
    };
    let mut heartbeat = tokio::time::interval_at(
        tokio::time::Instant::now() + std::time::Duration::from_secs(20),
        std::time::Duration::from_secs(20),
    );

    let setup_forwarded = session
        .forward_buffered(&mut ws, &mut codec, &mut connection, &mut bytes)
        .await;
    'session: loop {
        if !setup_forwarded {
            break;
        }
        tokio::select! {
            _ = heartbeat.tick() => {
                if !touch(&socket, &id, &secret, &session_id, surface).await && !authenticated(&socket, &id, &secret).await {
                    break;
                }
            }
            event = connection.next_event() => {
                let Ok(frame) = event else { break; };
                if let IpcPayload::Event(event) = frame.payload {
                    if !crate::remote_browser::event_visible(&id, &event) { continue; }
                    if !matches!(event, mxr_protocol::DaemonEvent::ServerStopping { .. }) && !authenticated(&socket, &id, &secret).await {
                        break;
                    }
                    if !send_frame(&mut ws, &mut codec, 0, IpcPayload::Event(crate::remote_browser::public_event(event))).await {
                        break;
                    }
                }
            }
            message = ws.next() => {
                match message {
                    Some(Ok(Message::Binary(data))) => {
                        let mut offset = 0;
                        while offset < data.len() {
                            let size = (LIMIT - bytes.len()).min(data.len() - offset);
                            if size == 0 { break 'session; }
                            bytes.extend_from_slice(&data[offset..offset + size]);
                            offset += size;
                            if !session.forward_buffered(&mut ws, &mut codec, &mut connection, &mut bytes).await {
                                break 'session;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if ws.send(Message::Pong(data)).await.is_err() { break; }
                    }
                    Some(Ok(Message::Pong(_))) => (),
                    _ => break,
                }
            }
        }
    }

    let _ = call(
        &socket,
        Request::RemoteAuthority {
            request: RemoteRequest::CloseSession {
                client_id: id,
                mail_secret: secret,
                session_id,
            },
        },
    )
    .await;
    let _ = ws.close().await;
}

struct Session<'a> {
    socket: &'a std::path::Path,
    id: &'a str,
    secret: &'a RemoteSecret,
    session_id: &'a str,
    surface: &'a str,
    declared_kind: ClientKind,
}

impl Session<'_> {
    /// Forward every complete frame in `bytes`. A pipelined client sends its
    /// first request with the declaration, so frames can already be buffered
    /// when setup ends. `false` ends the session.
    async fn forward_buffered(
        &self,
        ws: &mut WebSocket,
        codec: &mut IpcCodec,
        connection: &mut IpcConnection,
        bytes: &mut BytesMut,
    ) -> bool {
        loop {
            let frame = match codec.decode(bytes) {
                Ok(Some(frame)) => frame,
                Ok(None) => return true,
                Err(_) => return false,
            };
            if frame.source != self.declared_kind
                || matches!(
                    frame.payload,
                    IpcPayload::Request(Request::DeclareClient { .. })
                )
            {
                let response = Response::error_kinded(
                    "request conflicts with the declared client identity",
                    mxr_protocol::IpcErrorKind::Policy,
                );
                if !send_frame(ws, codec, frame.id, IpcPayload::Response(response)).await {
                    return false;
                }
                continue;
            }
            let IpcPayload::Request(request) = frame.payload else {
                return false;
            };
            if !touch(
                self.socket,
                self.id,
                self.secret,
                self.session_id,
                self.surface,
            )
            .await
                && !authenticated(self.socket, self.id, self.secret).await
            {
                return false;
            }
            let response = match request_with_events(
                connection,
                ws,
                codec,
                self.socket,
                self.id,
                self.secret,
                Request::RemoteRead {
                    expected_workspace: frame.expected_workspace,
                    client_id: self.id.to_owned(),
                    mail_secret: self.secret.clone(),
                    request: Box::new(request),
                },
            )
            .await
            {
                Ok(Relayed::Answered(response)) => (response, false),
                Ok(Relayed::TimedOut(response)) => (response, true),
                Err(()) => return false,
            };
            let (response, desynchronised) = response;
            if !send_frame(ws, codec, frame.id, IpcPayload::Response(response)).await
                || desynchronised
            {
                return false;
            }
        }
    }
}

async fn touch(
    socket: &std::path::Path,
    id: &str,
    secret: &RemoteSecret,
    session: &str,
    surface: &str,
) -> bool {
    matches!(
        call(
            socket,
            Request::RemoteAuthority {
                request: RemoteRequest::TouchSession {
                    client_id: id.into(),
                    mail_secret: secret.clone(),
                    session_id: session.into(),
                    surface: surface.into(),
                }
            }
        )
        .await,
        Ok(Response::Ok { .. })
    )
}

async fn send_frame(
    ws: &mut WebSocket,
    codec: &mut IpcCodec,
    id: u64,
    payload: IpcPayload,
) -> bool {
    let mut bytes = BytesMut::new();
    if codec
        .encode(
            IpcMessage {
                expected_workspace: None,
                id,
                source: ClientKind::Daemon,
                payload,
            },
            &mut bytes,
        )
        .is_err()
    {
        return false;
    }
    ws.send(Message::Binary(bytes.freeze())).await.is_ok()
}

pub async fn serve(socket: PathBuf, address: std::net::SocketAddr) -> Result<(), std::io::Error> {
    if !address.ip().is_loopback() {
        return Err(std::io::Error::other("Remote gateway must bind loopback"));
    }
    let listener = tokio::net::TcpListener::bind(address).await?;
    axum::serve(listener, router(socket)).await
}

/// Correlate a listener with its explicit socket without exposing host filesystem paths.
pub fn profile_id(socket: &std::path::Path) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        socket.as_os_str().as_encoded_bytes(),
    )
    .to_string()
}
async fn health(State(socket): State<PathBuf>) -> Json<serde_json::Value> {
    Json(
        serde_json::json!({"service":"mxr-remote-gateway","protocol_version":mxr_protocol::IPC_PROTOCOL_VERSION,"profile_id":profile_id(&socket)}),
    )
}
async fn browser_grant(
    State(socket): State<PathBuf>,
    headers: HeaderMap,
    Json(request): Json<RemoteRequest>,
) -> Result<Json<Response>, StatusCode> {
    if headers.contains_key("origin") || !matches!(request, RemoteRequest::IssueBrowserCode { .. })
    {
        return Err(StatusCode::FORBIDDEN);
    }
    public_response(call(&socket, Request::RemoteAuthority { request }).await?)
}

/// The advertised HTTPS origin is fixed by the host operator, never forwarded headers.
pub async fn serve_with_origin(
    socket: PathBuf,
    address: std::net::SocketAddr,
    origin: String,
) -> Result<(), std::io::Error> {
    if !address.ip().is_loopback() {
        return Err(std::io::Error::other("Remote gateway must bind loopback"));
    }
    let browser = crate::remote_browser::router(socket.clone(), &origin)?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let native = router(socket.clone()).merge(
        Router::new()
            .route("/api/v1/remote/browser-grants", post(browser_grant))
            .with_state(socket),
    );
    axum::serve(listener, native.fallback_service(browser)).await
}

async fn authenticated(socket: &std::path::Path, id: &str, secret: &RemoteSecret) -> bool {
    matches!(
        call(
            socket,
            Request::RemoteAuthority {
                request: RemoteRequest::Authenticate {
                    client_id: id.into(),
                    mail_secret: secret.clone()
                }
            }
        )
        .await,
        Ok(Response::Ok { .. })
    )
}

/// Forward lifecycle events while a provider operation is still in flight. The
/// ordinary event slot and stopping slot each retain at most one IPC frame.
async fn request_with_events(
    connection: &mut IpcConnection,
    ws: &mut WebSocket,
    codec: &mut IpcCodec,
    socket: &std::path::Path,
    id: &str,
    secret: &RemoteSecret,
    request: Request,
) -> Result<Relayed, ()> {
    use mxr_protocol::DaemonEvent;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };
    let (events, mut pending) = tokio::sync::mpsc::channel(1);
    let (stopping, mut stop_notice) = tokio::sync::watch::channel(None);
    let skipped = Arc::new(AtomicU64::new(0));
    let dropped = skipped.clone();
    let call = connection.request_response(
        request,
        move |event| {
            if matches!(event, DaemonEvent::ServerStopping { .. }) {
                stopping.send_replace(Some(event));
            } else if events.try_send(event).is_err() {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        },
        Some(REQUEST_LIMIT),
    );
    tokio::pin!(call);
    let mut events_open = true;
    let mut stopping_open = true;
    let mut notice_sent = false;
    loop {
        tokio::select! {
            biased;
            changed = stop_notice.changed(), if stopping_open => {
                if changed.is_err() { stopping_open = false; continue; }
                let notice = stop_notice.borrow_and_update().clone();
                if let Some(event) = notice {
                    if !send_frame(ws, codec, 0, IpcPayload::Event(event)).await { return Err(()); }
                    notice_sent = true;
                }
            }
            event = pending.recv(), if events_open => {
                let Some(event) = event else { events_open = false; continue; };
                if !crate::remote_browser::event_visible(id, &event) { continue; }
                if !authenticated(socket, id, secret).await { return Err(()); }
                if !send_frame(ws, codec, 0, IpcPayload::Event(crate::remote_browser::public_event(event))).await { return Err(()); }
            }
            response = &mut call => {
                if !notice_sent {
                    let notice = stop_notice.borrow_and_update().clone();
                    if let Some(event) = notice {
                        if !send_frame(ws, codec, 0, IpcPayload::Event(event)).await { return Err(()); }
                    }
                }
                while let Ok(event) = pending.try_recv() {
                    if crate::remote_browser::event_visible(id, &event) && authenticated(socket, id, secret).await
                        && !send_frame(ws, codec, 0, IpcPayload::Event(crate::remote_browser::public_event(event))).await { return Err(()); }
                }
                let skipped = skipped.load(Ordering::Relaxed);
                if skipped > 0 && !send_frame(ws, codec, 0, IpcPayload::Event(DaemonEvent::EventsLagged { skipped })).await { return Err(()); }
                return match response {
                    Ok(response) => Ok(Relayed::Answered(response)),
                    Err(mxr_client::ClientError::Timeout(limit)) => Ok(Relayed::TimedOut(timed_out(limit))),
                    Err(_) => Err(()),
                };
            }
        }
    }
}

fn timed_out(limit: std::time::Duration) -> Response {
    Response::Error {
        message: format!(
            "The request timed out: the mxr host did not answer within {} seconds. It may still finish on the host, so check the result before you repeat a change.",
            limit.as_secs_f64()
        ),
        kind: mxr_protocol::IpcErrorKind::Internal,
        code: "remote_request_timeout".into(),
        retryable: false,
        details: Some(serde_json::json!({ "timeout_secs": limit.as_secs_f64() })),
    }
}

#[cfg(test)]
mod tests;
