use crate::remote_authority::RemoteAuthority;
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
use mxr_core::RemoteSecret;
use mxr_protocol::{
    ClientKind, DaemonEvent, IpcCodec, IpcMessage, IpcPayload, RemoteRequest, Request, Response,
};
use mxr_sdk::IpcConnection;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::task::JoinSet;
use tokio_util::{
    bytes::BytesMut,
    codec::{Decoder, Encoder},
};

const LIMIT: usize = 16 * 1024 * 1024 + 4;
const MAX_IN_FLIGHT: usize = 8;
const MAX_QUEUED_FRAMES: usize = 64;
const EVENT_BUFFER: usize = 64;
#[cfg(not(test))]
const REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(125);
#[cfg(test)]
const REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_millis(300);

enum DispatchOutcome {
    Reply { id: u64, response: Box<Response> },
    Unauthorized,
    TransportFailed,
}

pub fn router(socket: PathBuf) -> Router {
    let authority = RemoteAuthority::new(socket);
    let native_api = crate::remote_browser::native_bearer_router(authority.clone());
    router_with_authority(authority).fallback_service(native_api)
}

fn router_with_authority(authority: Arc<RemoteAuthority>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/remote/pairings", post(pairing))
        .route("/api/v1/remote/self/deregister", post(cleanup))
        .route("/api/v1/remote/ipc", get(upgrade))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024))
        .with_state(authority)
}

async fn pairing(
    State(authority): State<Arc<RemoteAuthority>>,
    headers: HeaderMap,
    Json(request): Json<RemoteRequest>,
) -> Result<axum::response::Response, StatusCode> {
    if !matches!(
        request,
        RemoteRequest::StartPairing { .. } | RemoteRequest::ClaimPairing { .. }
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut response = authority.call(Request::RemoteAuthority { request }).await?;
    mxr_protocol::project_capabilities_for_peer(
        &mut response,
        crate::remote_browser::peer_protocol(&headers),
    );
    if matches!(&response, Response::Error { code, .. } if is_pairing_progress(code)) {
        return Ok((StatusCode::UNAUTHORIZED, Json(response)).into_response());
    }
    public_response(response).map(IntoResponse::into_response)
}

fn is_pairing_progress(code: &str) -> bool {
    matches!(
        code,
        mxr_protocol::PAIRING_WAITING_CODE
            | mxr_protocol::PAIRING_EXPIRED_CODE
            | mxr_protocol::PAIRING_CLOSED_CODE
    )
}

async fn cleanup(
    State(authority): State<Arc<RemoteAuthority>>,
    Json(request): Json<RemoteRequest>,
) -> Result<Json<Response>, StatusCode> {
    if !matches!(
        request,
        RemoteRequest::Cleanup { .. } | RemoteRequest::AbandonPairing { .. }
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    public_response(authority.call(Request::RemoteAuthority { request }).await?)
}

fn public_response(response: Response) -> Result<Json<Response>, StatusCode> {
    match response {
        Response::Ok { .. } => Ok(Json(response)),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn upgrade(
    State(authority): State<Arc<RemoteAuthority>>,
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
    let ready = authority
        .call(Request::RemoteRead {
            expected_workspace: None,
            client_id: id.clone(),
            mail_secret: secret.clone(),
            request: Box::new(Request::GetRemoteReady),
        })
        .await?;
    authority.observe_response(&id, &secret, &ready);
    match ready {
        Response::Ok { .. } => {}
        Response::Error {
            kind: mxr_protocol::IpcErrorKind::Auth,
            ..
        } => return Err(StatusCode::UNAUTHORIZED),
        Response::Error { .. } => return Err(StatusCode::SERVICE_UNAVAILABLE),
    }
    let mut response = ws
        .max_message_size(LIMIT)
        .max_frame_size(LIMIT)
        .on_upgrade(move |ws| session(ws, authority, id, secret))
        .into_response();
    response.headers_mut().insert(
        mxr_sdk::DECLARATION_PIPELINING_HEADER,
        axum::http::HeaderValue::from_static("1"),
    );
    Ok(response)
}

async fn session(
    mut ws: WebSocket,
    authority: Arc<RemoteAuthority>,
    id: String,
    secret: RemoteSecret,
) {
    let mut event_conn: Option<IpcConnection> = None;
    let mut declared_kind = None;
    let mut peer_protocol = mxr_protocol::IPC_PROTOCOL_VERSION;
    let setup_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut bytes = BytesMut::new();
    let mut codec = IpcCodec::new();

    while event_conn.is_none() {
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
                        || !mxr_protocol::is_ipc_protocol_compatible(
                            mxr_protocol::IPC_PROTOCOL_VERSION,
                            mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                            protocol_version,
                            protocol_version,
                        )
                    {
                        return;
                    }
                    match tokio::time::timeout_at(
                        setup_deadline,
                        IpcConnection::connect_supervised(authority.socket(), kind),
                    )
                    .await
                    {
                        Ok(Ok(opened)) => {
                            event_conn = Some(opened);
                            declared_kind = Some(kind);
                            peer_protocol = protocol_version;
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
                        Ok(Err(mxr_sdk::ClientError::Daemon {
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

    let Some(mut event_conn) = event_conn else {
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

    let (events_tx, mut pending_events) = tokio::sync::mpsc::channel(EVENT_BUFFER);
    let (stop_tx, mut stop_notice) = tokio::sync::watch::channel(None);
    let skipped = Arc::new(AtomicU64::new(0));
    let skipped_reader = skipped.clone();
    let authority_reader = authority.clone();
    let event_reader = tokio::spawn(async move {
        while let Ok(frame) = event_conn.next_event().await {
            if let IpcPayload::Event(event) = frame.payload {
                if matches!(event, DaemonEvent::ServerStopping { .. }) {
                    authority_reader.invalidate_all();
                    stop_tx.send_replace(Some(event));
                } else if events_tx.try_send(event).is_err() {
                    skipped_reader.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        authority_reader.invalidate_all();
    });

    let ctx = SessionContext {
        authority: authority.clone(),
        id: id.clone(),
        secret: secret.clone(),
        session_id: session_id.clone(),
        surface,
        declared_kind,
        peer_protocol,
        worker_pool: Arc::new(Mutex::new(Vec::new())),
    };
    let mut in_flight: JoinSet<DispatchOutcome> = JoinSet::new();
    let mut queued: VecDeque<IpcMessage> = VecDeque::new();
    let mut heartbeat = tokio::time::interval_at(
        tokio::time::Instant::now() + std::time::Duration::from_secs(20),
        std::time::Duration::from_secs(20),
    );

    let mut setup_ok = decode_into_queue(&mut codec, &mut bytes, &mut queued);
    if setup_ok {
        setup_ok = drain_queue(&mut ws, &mut codec, &mut queued, &mut in_flight, &ctx).await;
    }

    let mut stopping_open = true;
    let mut stop_sent = false;
    'session: loop {
        if !setup_ok {
            break;
        }
        tokio::select! {
            biased;
            changed = stop_notice.changed(), if stopping_open => {
                if changed.is_err() {
                    stopping_open = false;
                    continue;
                }
                let notice = stop_notice.borrow_and_update().clone();
                if let Some(event) = notice {
                    if !send_frame(&mut ws, &mut codec, 0, IpcPayload::Event(event)).await {
                        break 'session;
                    }
                    stop_sent = true;
                }
            }
            joined = in_flight.join_next(), if !in_flight.is_empty() => {
                match joined {
                    Some(Ok(DispatchOutcome::Reply { id: frame_id, response })) => {
                        if !send_frame(&mut ws, &mut codec, frame_id, IpcPayload::Response(*response)).await {
                            break 'session;
                        }
                    }
                    Some(
                        Ok(DispatchOutcome::Unauthorized | DispatchOutcome::TransportFailed)
                        | Err(_),
                    ) => {
                        break 'session;
                    }
                    None => {}
                }
                if !drain_queue(&mut ws, &mut codec, &mut queued, &mut in_flight, &ctx).await {
                    break 'session;
                }
            }
            event = pending_events.recv() => {
                let Some(event) = event else {
                    if !stop_sent {
                        let notice = stop_notice.borrow_and_update().clone();
                        if let Some(notice) = notice {
                            let _ = send_frame(&mut ws, &mut codec, 0, IpcPayload::Event(notice)).await;
                        }
                    }
                    break 'session;
                };
                if !crate::remote_browser::event_visible(&id, &event) {
                    continue;
                }
                if !authority.is_authenticated(&id, &secret).await {
                    break 'session;
                }
                if !send_frame(
                    &mut ws,
                    &mut codec,
                    0,
                    IpcPayload::Event(crate::remote_browser::public_event(event)),
                )
                .await
                {
                    break 'session;
                }
                let lagged = skipped.swap(0, Ordering::Relaxed);
                if lagged > 0
                    && !send_frame(
                        &mut ws,
                        &mut codec,
                        0,
                        IpcPayload::Event(DaemonEvent::EventsLagged { skipped: lagged }),
                    )
                    .await
                {
                    break 'session;
                }
            }
            _ = heartbeat.tick() => {
                if !authority.touch(&id, &secret, &session_id, surface, true).await
                    && !authority.is_authenticated(&id, &secret).await
                {
                    break 'session;
                }
            }
            message = ws.next(), if queued.len() < MAX_QUEUED_FRAMES => {
                match message {
                    Some(Ok(Message::Binary(data))) => {
                        let mut offset = 0;
                        while offset < data.len() {
                            let size = (LIMIT - bytes.len()).min(data.len() - offset);
                            if size == 0 {
                                break 'session;
                            }
                            bytes.extend_from_slice(&data[offset..offset + size]);
                            offset += size;
                            if !decode_into_queue(&mut codec, &mut bytes, &mut queued) {
                                break 'session;
                            }
                        }
                        if !drain_queue(&mut ws, &mut codec, &mut queued, &mut in_flight, &ctx).await {
                            break 'session;
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if ws.send(Message::Pong(data)).await.is_err() {
                            break 'session;
                        }
                    }
                    Some(Ok(Message::Pong(_))) => (),
                    _ => break 'session,
                }
            }
        }
    }

    event_reader.abort();
    in_flight.abort_all();
    authority.close_session(&id, &secret, &session_id).await;
    let _ = ws.close().await;
}

#[derive(Clone)]
struct SessionContext {
    authority: Arc<RemoteAuthority>,
    id: String,
    secret: RemoteSecret,
    session_id: String,
    surface: &'static str,
    declared_kind: ClientKind,
    peer_protocol: u32,
    worker_pool: Arc<Mutex<Vec<IpcConnection>>>,
}

fn decode_into_queue(
    codec: &mut IpcCodec,
    bytes: &mut BytesMut,
    queued: &mut VecDeque<IpcMessage>,
) -> bool {
    loop {
        match codec.decode(bytes) {
            Ok(Some(frame)) => queued.push_back(frame),
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

async fn drain_queue(
    ws: &mut WebSocket,
    codec: &mut IpcCodec,
    queued: &mut VecDeque<IpcMessage>,
    in_flight: &mut JoinSet<DispatchOutcome>,
    ctx: &SessionContext,
) -> bool {
    while in_flight.len() < MAX_IN_FLIGHT {
        let Some(frame) = queued.pop_front() else {
            return true;
        };
        if frame.source != ctx.declared_kind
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
        let task_ctx = ctx.clone();
        let frame_id = frame.id;
        let expected_workspace = frame.expected_workspace;
        in_flight.spawn(async move {
            dispatch_request(task_ctx, frame_id, expected_workspace, request).await
        });
    }
    true
}

async fn dispatch_request(
    ctx: SessionContext,
    frame_id: u64,
    expected_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
    request: Request,
) -> DispatchOutcome {
    if !ctx
        .authority
        .touch(&ctx.id, &ctx.secret, &ctx.session_id, ctx.surface, false)
        .await
        && !ctx.authority.is_authenticated(&ctx.id, &ctx.secret).await
    {
        return DispatchOutcome::Unauthorized;
    }
    let popped = ctx
        .worker_pool
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .pop();
    let mut connection = match popped {
        Some(connection) => connection,
        None => {
            match IpcConnection::connect_supervised(ctx.authority.socket(), ctx.declared_kind).await
            {
                Ok(connection) => connection,
                Err(_) => {
                    ctx.authority.invalidate_all();
                    return DispatchOutcome::TransportFailed;
                }
            }
        }
    };
    let remote = Request::RemoteRead {
        expected_workspace,
        client_id: ctx.id.clone(),
        mail_secret: ctx.secret.clone(),
        request: Box::new(request),
    };
    match connection
        .request_response(remote, |_| {}, Some(REQUEST_LIMIT))
        .await
    {
        Ok(mut response) => {
            ctx.authority
                .observe_response(&ctx.id, &ctx.secret, &response);
            mxr_protocol::project_capabilities_for_peer(&mut response, ctx.peer_protocol);
            mxr_protocol::project_unsubscribe_page_for_peer(&mut response, ctx.peer_protocol);
            let mut pool = ctx
                .worker_pool
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if pool.len() < MAX_IN_FLIGHT {
                pool.push(connection);
            }
            DispatchOutcome::Reply {
                id: frame_id,
                response: Box::new(response),
            }
        }
        Err(mxr_sdk::ClientError::Timeout(limit)) => DispatchOutcome::Reply {
            id: frame_id,
            response: Box::new(timed_out(limit)),
        },
        Err(_) => {
            ctx.authority.invalidate_all();
            DispatchOutcome::TransportFailed
        }
    }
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

pub fn profile_id(socket: &std::path::Path) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        socket.as_os_str().as_encoded_bytes(),
    )
    .to_string()
}
async fn health(State(authority): State<Arc<RemoteAuthority>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "service": "mxr-remote-gateway",
        "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
        "min_protocol_version": mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
        "profile_id": profile_id(authority.socket()),
    }))
}

async fn browser_grant(
    State(authority): State<Arc<RemoteAuthority>>,
    headers: HeaderMap,
    Json(request): Json<RemoteRequest>,
) -> Result<Json<Response>, StatusCode> {
    if headers.contains_key("origin") || !matches!(request, RemoteRequest::IssueBrowserCode { .. })
    {
        return Err(StatusCode::FORBIDDEN);
    }
    public_response(authority.call(Request::RemoteAuthority { request }).await?)
}

pub async fn serve_with_origin(
    socket: PathBuf,
    address: std::net::SocketAddr,
    origin: String,
) -> Result<(), std::io::Error> {
    if !address.ip().is_loopback() {
        return Err(std::io::Error::other("Remote gateway must bind loopback"));
    }
    let authority = RemoteAuthority::new(socket);
    let browser = crate::remote_browser::router_with_authority(authority.clone(), &origin)?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let native = router_with_authority(authority.clone()).merge(
        Router::new()
            .route("/api/v1/remote/browser-grants", post(browser_grant))
            .with_state(authority),
    );
    axum::serve(listener, native.fallback_service(browser)).await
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
