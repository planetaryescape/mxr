use crate::{auth::BridgeError, remote_browser, remote_browser::BrowserState};
use axum::{
    extract::{Path, State},
    routing::{delete, get, post},
    Json, Router,
};
use mxr_core::{RegisteredClient, RemoteCapability};
use mxr_protocol::{RemoteRequest, RemoteResponse, Request, ResponseData};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub(crate) fn routes(state: Arc<BrowserState>) -> Router {
    Router::new()
        .route("/api/v1/remote/admin/overview", get(overview))
        .route("/api/v1/remote/admin/keys", post(create_key))
        .route(
            "/api/v1/remote/admin/clients/{id}/revoke",
            post(revoke_client),
        )
        .route(
            "/api/v1/remote/admin/pairings/{id}/approve",
            post(approve_pairing),
        )
        .route(
            "/api/v1/remote/admin/pairings/{id}/reject",
            post(reject_pairing),
        )
        .route(
            "/api/v1/remote/admin/browser-approvals/{id}/approve",
            post(approve_browser),
        )
        .route(
            "/api/v1/remote/admin/browser-approvals/{id}/reject",
            post(reject_browser),
        )
        .route("/api/v1/remote/admin/passkeys/{id}", delete(delete_passkey))
        .with_state(state)
}

pub(crate) async fn call(
    state: &BrowserState,
    request: RemoteRequest,
) -> Result<RemoteResponse, BridgeError> {
    let Some(proof) = remote_browser::proof() else {
        return Err(BridgeError::Unauthorized);
    };
    match crate::ipc_request(
        state.authority_client.socket(),
        Request::RemoteAuthority { request },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority { mut response }) => {
            mxr_protocol::project_remote_response_for_peer(&mut response, proof.peer_protocol);
            Ok(response)
        }
        Ok(_) => Err(BridgeError::UnexpectedResponse),
        Err(BridgeError::Daemon {
            message,
            kind: mxr_protocol::IpcErrorKind::Auth,
        }) => Err(BridgeError::Forbidden {
            message,
            code: "remote_authority_denied".into(),
            details: None,
        }),
        Err(error) => Err(error),
    }
}

async fn overview(State(state): State<Arc<BrowserState>>) -> Result<Json<Value>, BridgeError> {
    let RemoteResponse::Clients { clients } = call(&state, RemoteRequest::Clients).await? else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let RemoteResponse::Clients { clients: keys } = call(&state, RemoteRequest::AccessKeys).await?
    else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let RemoteResponse::Pairings { pairings } = call(&state, RemoteRequest::Pairings).await? else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let RemoteResponse::BrowserApprovals { approvals } =
        call(&state, RemoteRequest::ListBrowserApprovals).await?
    else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let RemoteResponse::Passkeys { passkeys, .. } =
        call(&state, RemoteRequest::ListPasskeys).await?
    else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let key_ids: Vec<&str> = keys.iter().map(|key| key.client_id.as_str()).collect();
    let devices: Vec<&RegisteredClient> = clients
        .iter()
        .filter(|client| !key_ids.contains(&client.client_id.as_str()))
        .collect();
    let passkeys: Vec<_> = passkeys.into_iter().map(|stored| stored.record).collect();
    Ok(Json(json!({
        "self_client_id": remote_browser::proof().map(|proof| proof.parent),
        "devices": devices,
        "access_keys": keys,
        "pairings": pairings,
        "browser_approvals": approvals,
        "passkeys": passkeys,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateKeyBody {
    name: String,
    capabilities: Vec<RemoteCapability>,
}

async fn create_key(
    State(state): State<Arc<BrowserState>>,
    Json(body): Json<CreateKeyBody>,
) -> Result<Json<Value>, BridgeError> {
    match call(
        &state,
        RemoteRequest::CreateAccessKey {
            name: body.name,
            capabilities: body.capabilities,
        },
    )
    .await?
    {
        RemoteResponse::AccessKey { client, access_key } => Ok(Json(json!({
            "client": client,
            "access_key": access_key.expose(),
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewBody {
    dry_run: bool,
}

async fn revoke_client(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
    Json(body): Json<PreviewBody>,
) -> Result<Json<Value>, BridgeError> {
    match call(
        &state,
        RemoteRequest::RevokeClient {
            client_id: id,
            dry_run: body.dry_run,
        },
    )
    .await?
    {
        RemoteResponse::Client { client, dry_run } => {
            Ok(Json(json!({ "client": client, "dry_run": dry_run })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn approve_pairing(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
    Json(body): Json<PreviewBody>,
) -> Result<Json<Value>, BridgeError> {
    match call(
        &state,
        RemoteRequest::ApprovePairing {
            request_id: id,
            dry_run: body.dry_run,
        },
    )
    .await?
    {
        RemoteResponse::Pairing { pairing, dry_run } => {
            Ok(Json(json!({ "pairing": pairing, "dry_run": dry_run })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn reject_pairing(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, BridgeError> {
    deleted(call(&state, RemoteRequest::RejectPairing { request_id: id }).await?)
}

async fn approve_browser(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, BridgeError> {
    match call(
        &state,
        RemoteRequest::ApproveBrowserApproval {
            request_id: id,
            approved_by: String::new(),
        },
    )
    .await?
    {
        RemoteResponse::BrowserApproval { approval } => Ok(Json(json!({ "approval": approval }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn reject_browser(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, BridgeError> {
    deleted(
        call(
            &state,
            RemoteRequest::RejectBrowserApproval { request_id: id },
        )
        .await?,
    )
}

async fn delete_passkey(
    State(state): State<Arc<BrowserState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, BridgeError> {
    deleted(call(&state, RemoteRequest::DeletePasskey { credential_id: id }).await?)
}

fn deleted(response: RemoteResponse) -> Result<Json<Value>, BridgeError> {
    match response {
        RemoteResponse::Deleted => Ok(Json(json!({ "ok": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[cfg(test)]
mod tests;
