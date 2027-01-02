mod account_secrets;
mod admin_redaction;
mod llm_status;
use super::{HandlerResult, ResponseData};
use crate::state::AppState;
use mxr_protocol::{RemoteRequest, RemoteResponse};
use mxr_transport::{PeerAuth, PeerInfo};

#[derive(Debug, Clone)]
pub(crate) struct AdmissionProof {
    pub client_id: String,
    pub owner_client_id: String,
    pub mail_secret: mxr_core::RemoteSecret,
}

tokio::task_local! {
    static ADMISSION: AdmissionProof;
}

pub(crate) fn captured_proof() -> Option<AdmissionProof> {
    ADMISSION.try_with(Clone::clone).ok()
}

fn authority_error(error: sqlx::Error) -> super::HandlerError {
    match error {
        sqlx::Error::Protocol(message) if message.starts_with("Remote authority denied") => {
            super::HandlerError::RemoteAuthorityDenied(message)
        }
        other => other.into(),
    }
}

pub(super) async fn handle(
    state: &AppState,
    peer: &PeerInfo,
    request: &RemoteRequest,
) -> HandlerResult {
    if request.is_local_admin()
        && !matches!(
            peer.auth,
            PeerAuth::UnixPeer { .. } | PeerAuth::LocalProcess
        )
    {
        return Err(super::HandlerError::RemoteAuthorityDenied(
            "Remote hosting administration requires the explicit local Unix socket".into(),
        ));
    }
    let now = chrono::Utc::now().timestamp();
    let response = match request {
        RemoteRequest::TouchSession {
            client_id,
            mail_secret,
            session_id,
            surface,
        } => {
            let client = state
                .store
                .authenticate_remote_client(client_id, mail_secret, now)
                .await
                .map_err(authority_error)?;
            state
                .remote_lifecycle
                .touch(&client.client_id, session_id, surface, now)
                .map_err(super::HandlerError::RemoteAuthorityDenied)?;
            RemoteResponse::Client {
                client,
                dry_run: false,
            }
        }
        RemoteRequest::CloseSession {
            client_id,
            mail_secret,
            session_id,
        } => {
            let client = state
                .store
                .authenticate_remote_client(client_id, mail_secret, now)
                .await
                .map_err(authority_error)?;
            state
                .remote_lifecycle
                .close(&client.client_id, session_id, now);
            RemoteResponse::Client {
                client,
                dry_run: false,
            }
        }
        RemoteRequest::Sessions => RemoteResponse::Sessions {
            status: state.remote_lifecycle.snapshot(now),
        },
        RemoteRequest::Drain {
            dry_run,
            deadline_seconds,
        } => {
            if !dry_run {
                state.begin_remote_drain(*deadline_seconds);
            }
            let registered_clients = state
                .store
                .remote_clients()
                .await?
                .iter()
                .filter(|client| client.revoked_at.is_none() && client.expires_at > now)
                .count() as u64;
            let scheduled_sends: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM drafts WHERE status='draft' AND send_at IS NOT NULL",
            )
            .fetch_one(state.store.reader())
            .await?;
            let scheduled_snoozes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM snoozed")
                .fetch_one(state.store.reader())
                .await?;
            let scheduled_reminders: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM auto_reminders WHERE triggered_at IS NULL AND cancelled_at IS NULL")
                .fetch_one(state.store.reader()).await?;
            let active_jobs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mutation_jobs WHERE status IN ('queued','running') OR (kind='recoverable_archive' AND CASE WHEN json_valid(data_json) THEN json_extract(data_json,'$.running') ELSE 0 END=1)")
                .fetch_one(state.store.reader()).await?;
            let active_assistant_turns: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM assistant_conversations WHERE status='running'",
            )
            .fetch_one(state.store.reader())
            .await?;
            let mut status = state.remote_lifecycle.snapshot(now);
            if *dry_run && !status.draining {
                status.deadline_at = Some(now + i64::from((*deadline_seconds).clamp(1, 30)));
            }
            RemoteResponse::Drain {
                status,
                registered_clients,
                scheduled_sends: scheduled_sends as u64,
                scheduled_snoozes: scheduled_snoozes as u64,
                scheduled_reminders: scheduled_reminders as u64,
                active_jobs: active_jobs as u64,
                active_assistant_turns: active_assistant_turns as u64,
                dry_run: *dry_run,
            }
        }
        RemoteRequest::ResumeHosting => {
            if state.shutdown_requested() {
                return Err(super::HandlerError::RemoteAuthorityDenied(
                    "Daemon is stopping; wait for a new boot".into(),
                ));
            }
            state.remote_lifecycle.resume();
            RemoteResponse::Sessions {
                status: state.remote_lifecycle.snapshot(now),
            }
        }
        RemoteRequest::IssueBrowserCode {
            client_id,
            mail_secret,
        } => {
            let (code, expires_at) = state
                .store
                .issue_browser_code(client_id, mail_secret, now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserCode { code, expires_at }
        }
        RemoteRequest::ClaimBrowserCode {
            code,
            replace_session,
        } => {
            let (session_id, mail_secret, expires_at) = state
                .store
                .claim_browser_code_replacing(code, replace_session.as_ref(), now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserSession {
                session_id,
                mail_secret,
                expires_at,
            }
        }
        RemoteRequest::CreateAccessKey { name, capabilities } => {
            let (client, access_key) = state
                .store
                .create_remote_access_key(name, capabilities, now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::AccessKey { client, access_key }
        }
        RemoteRequest::AccessKeys => RemoteResponse::Clients {
            clients: state
                .store
                .remote_access_keys()
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::ClaimBrowserKey {
            client_id,
            mail_secret,
            replace_session,
        } => {
            let (session_id, mail_secret, expires_at) = state
                .store
                .claim_browser_key_replacing(client_id, mail_secret, replace_session.as_ref(), now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserSession {
                session_id,
                mail_secret,
                expires_at,
            }
        }
        RemoteRequest::Status => RemoteResponse::Status {
            authority: state
                .store
                .remote_authority_status()
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::Pairings => RemoteResponse::Pairings {
            pairings: state
                .store
                .remote_pairings(now)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::Clients => RemoteResponse::Clients {
            clients: state
                .store
                .remote_clients()
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::StartPairing {
            name,
            capabilities,
            mail_verifier,
            cleanup_verifier,
        } => RemoteResponse::Pairing {
            pairing: state
                .store
                .start_remote_pairing(name, capabilities, mail_verifier, cleanup_verifier, now)
                .await
                .map_err(authority_error)?,
            dry_run: false,
        },
        RemoteRequest::ApprovePairing {
            request_id,
            dry_run,
        } => RemoteResponse::Pairing {
            pairing: state
                .store
                .approve_remote_pairing(request_id, *dry_run, now)
                .await
                .map_err(authority_error)?,
            dry_run: *dry_run,
        },
        RemoteRequest::ClaimPairing {
            request_id,
            mail_secret,
            cleanup_secret,
        } => {
            let client = match state
                .store
                .claim_remote_pairing(request_id, mail_secret, cleanup_secret, now)
                .await
            {
                Ok(client) => client,
                Err(error) => {
                    return Err(claim_refusal(
                        state,
                        request_id,
                        mail_secret,
                        cleanup_secret,
                        now,
                        error,
                    )
                    .await)
                }
            };
            RemoteResponse::Client {
                client,
                dry_run: false,
            }
        }
        RemoteRequest::Authenticate {
            client_id,
            mail_secret,
        } => RemoteResponse::Client {
            client: state
                .store
                .authenticate_remote_client(client_id, mail_secret, now)
                .await
                .map_err(authority_error)?,
            dry_run: false,
        },
        RemoteRequest::RevokeClient { client_id, dry_run } => {
            let client = state
                .store
                .revoke_remote_client(client_id, *dry_run, now)
                .await
                .map_err(authority_error)?;
            if !dry_run {
                state.remote_lifecycle.close_client(client_id, now);
            }
            RemoteResponse::Client {
                client,
                dry_run: *dry_run,
            }
        }
        RemoteRequest::GrantClient {
            client_id,
            capabilities,
            dry_run,
        } => RemoteResponse::Client {
            client: state
                .store
                .grant_remote_client(client_id, capabilities, *dry_run, now)
                .await
                .map_err(authority_error)?,
            dry_run: *dry_run,
        },
        RemoteRequest::AbandonPairing { cleanup_secret } => {
            state
                .store
                .abandon_remote_pairing(cleanup_secret, now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::Cleaned {
                client_id: String::new(),
            }
        }
        RemoteRequest::Cleanup {
            client_id,
            cleanup_secret,
        } => {
            state
                .store
                .cleanup_remote_client(client_id, cleanup_secret, now)
                .await
                .map_err(authority_error)?;
            state.remote_lifecycle.close_client(client_id, now);
            RemoteResponse::Cleaned {
                client_id: client_id.clone(),
            }
        }
        RemoteRequest::ListPasskeys => {
            let workspace_id = state
                .store
                .read_archive_workspace()
                .await
                .map_err(authority_error)?
                .map(|(workspace_id, _)| workspace_id);
            let passkeys = state
                .store
                .list_remote_passkeys()
                .await
                .map_err(authority_error)?;
            RemoteResponse::Passkeys {
                passkeys,
                workspace_id,
            }
        }
        RemoteRequest::GetPasskey { credential_id } => RemoteResponse::Passkey {
            passkey: state
                .store
                .get_remote_passkey(credential_id)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::HasPasskeys => {
            let has_passkeys = state
                .store
                .has_remote_passkeys()
                .await
                .map_err(authority_error)?;
            let workspace_id = state
                .store
                .read_archive_workspace()
                .await
                .map_err(authority_error)?
                .map(|(workspace_id, _)| workspace_id);
            RemoteResponse::HasPasskeys {
                has_passkeys,
                workspace_id,
            }
        }
        RemoteRequest::RegisterPasskey {
            record,
            passkey_json,
        } => RemoteResponse::PasskeyRecord {
            passkey: state
                .store
                .register_remote_passkey(record, passkey_json, now)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::CompletePasskeyAuth {
            credential_id,
            expected_passkey_json,
            passkey_json,
            backed_up,
            replace_session,
        } => {
            let (session_id, mail_secret, expires_at) = state
                .store
                .complete_passkey_auth(
                    credential_id,
                    expected_passkey_json,
                    passkey_json,
                    *backed_up,
                    replace_session.as_ref(),
                    now,
                )
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserSession {
                session_id,
                mail_secret,
                expires_at,
            }
        }
        RemoteRequest::RenamePasskey {
            credential_id,
            name,
        } => RemoteResponse::PasskeyRecord {
            passkey: state
                .store
                .rename_remote_passkey(credential_id, name)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::DeletePasskey { credential_id } => {
            state
                .store
                .delete_remote_passkey(credential_id)
                .await
                .map_err(authority_error)?;
            state
                .remote_lifecycle
                .close_client(&format!("host-passkey:{credential_id}"), now);
            RemoteResponse::Deleted
        }
        RemoteRequest::StartBrowserApproval { device_name } => {
            let (approval, claim_secret) = state
                .store
                .start_browser_approval(device_name, now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserApprovalStarted {
                approval,
                claim_secret,
            }
        }
        RemoteRequest::ListBrowserApprovals => RemoteResponse::BrowserApprovals {
            approvals: state
                .store
                .list_browser_approvals(now)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::ApproveBrowserApproval {
            request_id,
            approved_by,
        } => RemoteResponse::BrowserApproval {
            approval: state
                .store
                .approve_browser_approval(request_id, approved_by, now)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::RejectBrowserApproval { request_id } => {
            state
                .store
                .reject_browser_approval(request_id)
                .await
                .map_err(authority_error)?;
            RemoteResponse::Deleted
        }
        RemoteRequest::CancelBrowserApproval {
            request_id,
            claim_secret,
        } => {
            state
                .store
                .cancel_browser_approval(request_id, claim_secret)
                .await
                .map_err(authority_error)?;
            RemoteResponse::Deleted
        }
        RemoteRequest::RevokeBrowserSession {
            session_id,
            mail_secret,
        } => {
            if let Ok(client) = state
                .store
                .authenticate_remote_client(session_id, mail_secret, now)
                .await
            {
                if let Some(raw_session) = session_id.strip_prefix("browser:") {
                    state
                        .remote_lifecycle
                        .close(&client.client_id, raw_session, now);
                }
            }
            state
                .store
                .revoke_browser_session(session_id, mail_secret)
                .await
                .map_err(authority_error)?;
            RemoteResponse::Deleted
        }
        RemoteRequest::PollBrowserApproval {
            request_id,
            claim_secret,
            replace_session,
        } => match state
            .store
            .poll_browser_approval(request_id, claim_secret, replace_session.as_ref(), now)
            .await
            .map_err(authority_error)?
        {
            mxr_store::BrowserApprovalPoll::Pending => RemoteResponse::BrowserApprovalPoll {
                status: "pending".into(),
                session_id: None,
                mail_secret: None,
                expires_at: None,
            },
            mxr_store::BrowserApprovalPoll::Approved {
                session_id,
                mail_secret,
                expires_at,
            } => RemoteResponse::BrowserApprovalPoll {
                status: "approved".into(),
                session_id: Some(session_id),
                mail_secret: Some(mail_secret),
                expires_at: Some(expires_at),
            },
            mxr_store::BrowserApprovalPoll::Expired => RemoteResponse::BrowserApprovalPoll {
                status: "expired".into(),
                session_id: None,
                mail_secret: None,
                expires_at: None,
            },
        },
        RemoteRequest::RejectPairing { request_id } => {
            state
                .store
                .reject_remote_pairing(request_id)
                .await
                .map_err(authority_error)?;
            RemoteResponse::Deleted
        }
        RemoteRequest::IssueQrTicket { created_by } => {
            let (ticket, expires_at) = state
                .store
                .issue_qr_ticket(created_by, now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::QrTicket { ticket, expires_at }
        }
        RemoteRequest::ClaimQrTicket {
            ticket,
            label,
            replace_session,
        } => {
            let (session_id, mail_secret, expires_at) = state
                .store
                .claim_qr_ticket(ticket, label, replace_session.as_ref(), now)
                .await
                .map_err(authority_error)?;
            RemoteResponse::BrowserSession {
                session_id,
                mail_secret,
                expires_at,
            }
        }
        RemoteRequest::BrowserSessions => RemoteResponse::BrowserSessions {
            sessions: state
                .store
                .list_browser_sessions(now)
                .await
                .map_err(authority_error)?,
        },
        RemoteRequest::EndBrowserSession { session_id } => {
            let Some(session) = state
                .store
                .end_browser_session(session_id, now)
                .await
                .map_err(authority_error)?
            else {
                return Err(admin_target_error(
                    mxr_protocol::IpcErrorKind::NotFound,
                    "remote_target_not_found",
                    "This browser sign-in was not found; it may already have ended",
                ));
            };
            let owner = match (&session.parent_client_id, &session.passkey_id) {
                (Some(parent), _) => parent.clone(),
                (None, Some(passkey)) => format!("host-passkey:{passkey}"),
                (None, None) => format!("host-browser:{session_id}"),
            };
            state.remote_lifecycle.close(&owner, session_id, now);
            RemoteResponse::Deleted
        }
    };
    Ok(ResponseData::RemoteAuthority { response })
}

async fn claim_refusal(
    state: &AppState,
    request_id: &str,
    mail_secret: &mxr_core::RemoteSecret,
    cleanup_secret: &mxr_core::RemoteSecret,
    now: i64,
    error: sqlx::Error,
) -> super::HandlerError {
    use mxr_store::RemotePairingState;
    let (code, message, retryable) = match state
        .store
        .remote_pairing_state(request_id, mail_secret, cleanup_secret, now)
        .await
    {
        Ok(RemotePairingState::Waiting) => (
            mxr_protocol::PAIRING_WAITING_CODE,
            "This request is waiting for approval on the host",
            true,
        ),
        Ok(RemotePairingState::Expired) => (
            mxr_protocol::PAIRING_EXPIRED_CODE,
            "This request ran out before the host approved it",
            false,
        ),
        Ok(RemotePairingState::Closed) => (
            mxr_protocol::PAIRING_CLOSED_CODE,
            "The host declined this request, or no longer has it",
            false,
        ),
        Ok(RemotePairingState::Denied) | Err(_) => return authority_error(error),
    };
    super::HandlerError::RemoteResponse(Box::new(mxr_protocol::Response::Error {
        message: message.into(),
        kind: mxr_protocol::IpcErrorKind::Auth,
        code: code.into(),
        retryable,
        details: None,
    }))
}

pub(super) fn grant_denial(
    client: &mxr_core::RegisteredClient,
    request: &mxr_protocol::Request,
) -> Option<super::HandlerError> {
    use mxr_core::RemoteCapability::{MailAi, MailSend, MailTriage, RemoteAdmin};
    if mxr_protocol::remote_read_allowed(request) {
        return None;
    }
    let grants = [
        (MailSend, mxr_protocol::remote_send_allowed(request)),
        (MailTriage, mxr_protocol::remote_triage_allowed(request)),
        (MailAi, mxr_protocol::remote_ai_allowed(request)),
        (RemoteAdmin, mxr_protocol::remote_admin_allowed(request)),
    ];
    if grants
        .iter()
        .any(|(capability, allowed)| *allowed && client.capabilities.contains(capability))
    {
        return None;
    }
    let operation = super::request_kind(request);
    let missing: Vec<&mxr_core::RemoteCapability> = grants
        .iter()
        .filter(|(_, allowed)| *allowed)
        .map(|(capability, _)| capability)
        .collect();
    let Some(first) = missing.first() else {
        return Some(super::HandlerError::RemoteAuthorityDenied(format!(
            "Remote operation `{operation}` runs only on the host; run it on the host machine"
        )));
    };
    let flags: Vec<&str> = missing.iter().map(|c| grant_flag(c)).collect();
    let grant_command = format!(
        "mxr serve clients grant {} {} --confirm",
        client.client_id,
        grant_flag(first)
    );
    let message = if missing.contains(&&RemoteAdmin) {
        format!(
            "Remote operation `{operation}` needs a host-approved grant this connection lacks; only the host can grant it: run {grant_command} on the host"
        )
    } else {
        format!(
            "Remote operation `{operation}` needs a host-approved grant this connection lacks; grant it on the host with {grant_command}, or pair again with mxr connect <host> {} and approve it on the host",
            flags.join(" or ")
        )
    };
    Some(super::HandlerError::RemoteResponse(Box::new(
        mxr_protocol::Response::Error {
            message,
            kind: mxr_protocol::IpcErrorKind::Auth,
            code: "remote_grant_required".into(),
            retryable: false,
            details: Some(serde_json::json!({
                "operation": operation,
                "missing_capabilities": missing,
                "client_id": client.client_id,
                "grant_command": grant_command,
            })),
        },
    )))
}

fn grant_flag(capability: &mxr_core::RemoteCapability) -> &'static str {
    match capability {
        mxr_core::RemoteCapability::MailRead => "--allow-read",
        mxr_core::RemoteCapability::MailSend => "--allow-send",
        mxr_core::RemoteCapability::MailTriage => "--allow-triage",
        mxr_core::RemoteCapability::MailAi => "--allow-ai",
        mxr_core::RemoteCapability::RemoteAdmin => "--allow-admin",
    }
}

fn admin_target_error(
    kind: mxr_protocol::IpcErrorKind,
    code: &str,
    message: &str,
) -> super::HandlerError {
    super::HandlerError::RemoteResponse(Box::new(mxr_protocol::Response::Error {
        message: message.into(),
        kind,
        code: code.into(),
        retryable: false,
        details: None,
    }))
}

async fn admin_target_refusal(
    state: &AppState,
    request: &RemoteRequest,
    now: i64,
) -> Result<Option<super::HandlerError>, super::HandlerError> {
    use mxr_protocol::IpcErrorKind::{InvalidRequest, NotFound};
    use mxr_store::{RemoteTarget, RemoteTargetState};
    let (target, noun) = match request {
        RemoteRequest::RevokeClient { client_id, .. } => {
            (RemoteTarget::Client(client_id), "device")
        }
        RemoteRequest::ApprovePairing { request_id, .. }
        | RemoteRequest::RejectPairing { request_id } => {
            (RemoteTarget::Pairing(request_id), "pairing request")
        }
        RemoteRequest::ApproveBrowserApproval { request_id, .. }
        | RemoteRequest::RejectBrowserApproval { request_id } => (
            RemoteTarget::BrowserApproval(request_id),
            "browser sign-in request",
        ),
        RemoteRequest::DeletePasskey { credential_id } => {
            (RemoteTarget::Passkey(credential_id), "passkey")
        }
        _ => return Ok(None),
    };
    let found = state
        .store
        .remote_target_state(target, now)
        .await
        .map_err(authority_error)?;
    Ok(match found {
        RemoteTargetState::Live => None,
        RemoteTargetState::Missing => Some(admin_target_error(
            NotFound,
            "remote_target_not_found",
            &format!("This {noun} was not found; it may already be handled"),
        )),
        RemoteTargetState::Expired => Some(admin_target_error(
            InvalidRequest,
            "remote_request_expired",
            &format!("This {noun} expired; start it again"),
        )),
        RemoteTargetState::Locked => Some(admin_target_error(
            InvalidRequest,
            "remote_request_conflict",
            &format!("This {noun} is locked after too many failed claims; start it again"),
        )),
    })
}

fn admin_refusal(message: &str) -> super::HandlerError {
    super::HandlerError::RemoteResponse(Box::new(mxr_protocol::Response::Error {
        message: message.into(),
        kind: mxr_protocol::IpcErrorKind::Policy,
        code: "remote_admin_refused".into(),
        retryable: false,
        details: None,
    }))
}

async fn remote_admin(
    state: &AppState,
    client: &mxr_core::RegisteredClient,
    request: &RemoteRequest,
) -> HandlerResult {
    use mxr_core::RemoteCapability::{MailAi, MailRead, MailSend, MailTriage, RemoteAdmin};
    if !client.capabilities.contains(&RemoteAdmin)
        || !mxr_protocol::remote_admin_allowed(&mxr_protocol::Request::RemoteAuthority {
            request: request.clone(),
        })
    {
        return Err(super::HandlerError::RemoteAuthorityDenied(
            "Device management needs the remote_admin grant from the host".into(),
        ));
    }
    let now = chrono::Utc::now().timestamp();
    if let Some(refusal) = admin_target_refusal(state, request, now).await? {
        return Err(refusal);
    }
    let holds_all = |wanted: &[mxr_core::RemoteCapability]| {
        wanted
            .iter()
            .all(|capability| client.capabilities.contains(capability))
    };
    let request = match request {
        RemoteRequest::CreateAccessKey { capabilities, .. } => {
            if capabilities.contains(&RemoteAdmin) {
                return Err(admin_refusal(
                    "Only the computer that runs mxr can grant device management",
                ));
            }
            if !holds_all(capabilities) {
                return Err(admin_refusal(
                    "A device cannot create a key with access it does not have",
                ));
            }
            request.clone()
        }
        RemoteRequest::RevokeClient { client_id, .. } if *client_id == client.client_id => {
            return Err(admin_refusal(
                "A device cannot revoke itself here; sign out on that device instead",
            ));
        }
        RemoteRequest::ApprovePairing { request_id, .. } => {
            let pairings = state
                .store
                .remote_pairings(now)
                .await
                .map_err(authority_error)?;
            if let Some(pairing) = pairings.iter().find(|p| p.request_id == *request_id) {
                if pairing.capabilities.contains(&RemoteAdmin) {
                    return Err(admin_refusal(
                        "Only the computer that runs mxr can grant device management",
                    ));
                }
                if !holds_all(&pairing.capabilities) {
                    return Err(admin_refusal(
                        "A device cannot approve a pairing with access it does not have",
                    ));
                }
            }
            request.clone()
        }
        RemoteRequest::ApproveBrowserApproval { request_id, .. } => {
            if !holds_all(&[MailRead, MailSend, MailTriage, MailAi]) {
                return Err(admin_refusal(
                    "Approving a browser sign-in needs read, send, triage and AI access on this device",
                ));
            }
            let approval = state
                .store
                .approve_browser_approval_for_client(request_id, client, now)
                .await
                .map_err(authority_error)?;
            return Ok(ResponseData::RemoteAuthority {
                response: RemoteResponse::BrowserApproval { approval },
            });
        }
        other => other.clone(),
    };
    let mut data = handle(state, &PeerInfo::local(), &request).await?;
    if let ResponseData::RemoteAuthority {
        response: RemoteResponse::Passkeys { passkeys, .. },
    } = &mut data
    {
        for passkey in passkeys {
            passkey.passkey_json.clear();
        }
    }
    Ok(data)
}

#[cfg(test)]
pub(super) async fn read(
    state: &std::sync::Arc<AppState>,
    client_id: &str,
    mail_secret: &mxr_core::RemoteSecret,
    request: &mxr_protocol::Request,
) -> HandlerResult {
    read_owned(state, client_id, mail_secret, request, None).await
}

#[cfg(test)]
pub(super) async fn read_owned(
    state: &std::sync::Arc<AppState>,
    client_id: &str,
    mail_secret: &mxr_core::RemoteSecret,
    request: &mxr_protocol::Request,
    owner: Option<&mxr_protocol::ArchiveWorkspaceData>,
) -> HandlerResult {
    read_owned_as(
        state,
        client_id,
        mail_secret,
        request,
        owner,
        mxr_protocol::ClientKind::Cli,
    )
    .await
}

pub(super) async fn read_owned_as(
    state: &std::sync::Arc<AppState>,
    client_id: &str,
    mail_secret: &mxr_core::RemoteSecret,
    request: &mxr_protocol::Request,
    owner: Option<&mxr_protocol::ArchiveWorkspaceData>,
    source: mxr_protocol::ClientKind,
) -> HandlerResult {
    use mxr_protocol::{Request, Response};
    let client = state
        .store
        .authenticate_remote_client(client_id, mail_secret, chrono::Utc::now().timestamp())
        .await
        .map_err(authority_error)?;
    let _admission = state.remote_lifecycle.admit(request).map_err(|message| {
        let status = state
            .remote_lifecycle
            .snapshot(chrono::Utc::now().timestamp());
        super::HandlerError::RemoteResponse(Box::new(mxr_protocol::Response::Error {
            message,
            kind: mxr_protocol::IpcErrorKind::RateLimited,
            code: "remote_host_stopping".into(),
            retryable: true,
            details: Some(
                serde_json::json!({"boot_id":status.boot_id,"deadline_at":status.deadline_at}),
            ),
        }))
    })?;
    if let Some(denial) = grant_denial(&client, request) {
        return Err(denial);
    }
    if matches!(request, Request::ApplyComposeProposal { .. })
        && !client
            .capabilities
            .contains(&mxr_core::RemoteCapability::MailSend)
    {
        return Err(super::HandlerError::RemoteAuthorityDenied(
            "Applying writing help requires host-approved send access".into(),
        ));
    }
    super::workspace_owner::validate(state, request, owner).await.map_err(|response| {
        if matches!(&*response, Response::Error { code, .. } if code == "workspace_owner_unavailable") {
            sanitize_error(*response)
        } else { super::HandlerError::RemoteResponse(response) }
    })?;
    super::enforce_client_profile(state, &state.config_snapshot(), source, request)
        .await
        .map_err(|_| {
            super::HandlerError::RemoteResponse(Box::new(Response::error_kinded(
                format!(
                    "Request `{}` rejected by host {} profile",
                    super::request_kind(request),
                    source.as_str()
                ),
                mxr_protocol::IpcErrorKind::Policy,
            )))
        })?;
    if matches!(
        request,
        Request::GetRemoteReady | Request::GetArchiveWorkspace
    ) {
        let authority = state
            .store
            .remote_authority_status()
            .await
            .map_err(authority_error)?;
        let (workspace_id, recovery_generation) = state.store.archive_workspace().await?;
        let workspace = mxr_protocol::ArchiveWorkspaceData {
            workspace_id,
            recovery_generation,
        };
        if matches!(request, Request::GetArchiveWorkspace) {
            return Ok(ResponseData::ArchiveWorkspace { workspace });
        }
        let lifecycle = state
            .remote_lifecycle
            .snapshot(chrono::Utc::now().timestamp());
        return Ok(ResponseData::RemoteReady {
            accepting_mail: !lifecycle.draining,
            shutdown_deadline_at: lifecycle.deadline_at,
            boot_id: state.remote_lifecycle.boot_id().into(),
            attachment_transfer_supported: true,
            capabilities: client.capabilities,
            draft_attachment_upload_supported: true,
            draft_revision_supported: true,
            send_outcome_supported: true,
            protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
            min_protocol_version: Some(mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION),
            host_id: authority.host_id.ok_or_else(|| {
                super::HandlerError::RemoteAuthorityDenied("Host authority unavailable".into())
            })?,
            workspace,
            client_id: client_id.into(),
        });
    }
    match request {
        Request::SaveDraft { draft }
        | Request::UpdateDraft { draft }
        | Request::SaveDraftToServer { draft }
        | Request::SendDraft { draft, .. }
        | Request::CheckDraftSafety { draft, .. }
        | Request::ExtractDraftCommitments { draft }
        | Request::PreviewDraft { draft, .. } => super::draft_preview::require_portable(draft)?,
        _ => (),
    }
    if let Request::ScheduleSend { draft_id, .. } = request {
        let draft = state
            .store
            .get_draft(draft_id)
            .await?
            .ok_or("Draft not found")?;
        super::draft_preview::require_portable(&draft)?;
    }
    if let Err(message) =
        super::enforce_safety_policy(state.config_snapshot().general.safety_policy, request)
    {
        return Err(super::HandlerError::RemoteResponse(Box::new(
            Response::error(message),
        )));
    }
    if let Request::RemoteAuthority { request } = request {
        return remote_admin(state, &client, request).await;
    }
    if let Request::CheckDraftSafety { draft, context } = request {
        let ResponseData::DraftPreview { report, .. } =
            sanitize_result(super::draft_preview::preview(state, draft, context, &[]).await)?
        else {
            return Err("Unexpected draft preview".into());
        };
        return Ok(ResponseData::DraftSafetyReportResponse { report });
    }
    if let Request::SendDraft {
        draft,
        send_identity,
        override_safety_token,
        only_if_held,
    } = request
    {
        return sanitize_result(
            super::mutations::send_draft_remote(
                state,
                draft,
                send_identity.as_ref(),
                override_safety_token.as_deref(),
                *only_if_held,
            )
            .await,
        );
    }
    if let Request::SendStoredDraft {
        draft_id,
        send_identity,
        override_safety_token,
        managed_attachments_reviewed,
    } = request
    {
        if !managed_attachments_reviewed {
            return Err(super::HandlerError::InvalidRequest(
                "Review portable attachments before sending".into(),
            ));
        }
        let result = super::mutations::send_stored_draft_remote(
            state,
            draft_id,
            send_identity.as_ref(),
            override_safety_token.as_deref(),
        )
        .await;
        return sanitize_result(result);
    }
    let guarded = account_secrets::guard(request)?;
    let request = guarded.as_ref().unwrap_or(request);
    let response = ADMISSION
        .scope(
            AdmissionProof {
                client_id: client_id.to_owned(),
                owner_client_id: client.client_id.clone(),
                mail_secret: mail_secret.clone(),
            },
            Box::pin(super::dispatch(
                state,
                source,
                &PeerInfo {
                    auth: PeerAuth::TokenRequired,
                },
                request,
            )),
        )
        .await;
    match response {
        Response::Ok { mut data } => {
            if let ResponseData::Accounts { accounts } = &mut data {
                for account in accounts {
                    account.sync = None;
                    account.send = None;
                }
            }
            if let ResponseData::HtmlImageAssets { assets, .. } = &mut data {
                for asset in assets {
                    asset.path = None;
                    asset.detail = None;
                }
            }
            match &mut data {
                ResponseData::LlmStatus { snapshot } => llm_status::project(
                    snapshot,
                    client
                        .capabilities
                        .contains(&mxr_core::RemoteCapability::MailAi),
                    format!(
                        "{}:{}",
                        state.remote_lifecycle.boot_id(),
                        state.llm.policy_generation()
                    ),
                ),
                ResponseData::SyncStatus { sync } => sanitize_sync_status(sync),
                ResponseData::SemanticStatus { snapshot } => {
                    for record in &mut snapshot.profiles {
                        if record.last_error.is_some() {
                            record.last_error =
                                Some("Indexing failed; inspect host diagnostics".into());
                        }
                    }
                }
                ResponseData::Status {
                    daemon_pid,
                    daemon_build_id,
                    recovery,
                    sync_statuses,
                    feature_health,
                    ..
                } => {
                    *daemon_pid = None;
                    *daemon_build_id = None;
                    *recovery = None;
                    sync_statuses.iter_mut().for_each(sanitize_sync_status);
                    if let Some(health) = feature_health {
                        sanitize_feature_health(health);
                    }
                }
                ResponseData::DaemonIdentity {
                    daemon_pid,
                    daemon_build_id,
                    ..
                } => {
                    *daemon_pid = 0;
                    daemon_build_id.clear();
                }
                ResponseData::SyncBatch { results } => {
                    for account in results {
                        if account.error.is_some() {
                            account.error = Some("Sync failed; inspect host diagnostics".into());
                        }
                    }
                }
                ResponseData::Freshness { freshness } => {
                    for account in &mut freshness.accounts {
                        if let Some(error) = &mut account.last_sync_error {
                            error.message = "Sync failed; inspect host diagnostics".into();
                        }
                    }
                }
                ResponseData::AssistantConversation { conversation } => {
                    if conversation.last_error.is_some() {
                        conversation.last_error =
                            Some("The assistant turn failed; inspect host diagnostics".into());
                    }
                    conversation.last_error_detail = None;
                }
                ResponseData::Jobs { jobs } => jobs.iter_mut().for_each(sanitize_job),
                ResponseData::Job { job } => sanitize_job(job),
                ResponseData::MutationResult { result } => sanitize_mutation(result),
                ResponseData::ArchiveOperation { operation } => {
                    for item in &mut operation.items {
                        if item.reason.is_some() {
                            item.reason = Some("Inspect the operation on the host".into());
                        }
                    }
                }
                ResponseData::EventChanges { events, .. } => {
                    crate::event_changes::sanitize_remote_events(&client.client_id, events);
                }
                _ => (),
            }
            if let ResponseData::Bodies { failures, .. } = &mut data {
                for failure in failures {
                    failure.error = "Body unavailable on the remote host".into();
                }
            }
            let bodies: &mut [mxr_core::MessageBody] = match &mut data {
                ResponseData::Body { body } => std::slice::from_mut(body),
                ResponseData::Bodies { bodies, .. } => bodies,
                _ => &mut [],
            };
            for body in bodies {
                for attachment in &mut body.attachments {
                    attachment.local_path = None;
                }
            }
            if mxr_protocol::remote_admin_allowed(request) {
                admin_redaction::AdminRedaction::for_request(request).data(&mut data);
            }
            match &mut data {
                ResponseData::Draft { draft } => super::draft_preview::require_portable(draft)?,
                ResponseData::Drafts { drafts } => {
                    drafts.retain(|draft| super::draft_preview::require_portable(draft).is_ok());
                }
                _ => (),
            }
            Ok(data)
        }
        error if mxr_protocol::remote_admin_allowed(request) => {
            Err(super::HandlerError::RemoteResponse(Box::new(
                admin_redaction::AdminRedaction::for_request(request).error(error),
            )))
        }
        error => Err(sanitize_error(error)),
    }
}

fn sanitize_sync_status(sync: &mut mxr_protocol::AccountSyncStatus) {
    if sync.last_error.is_some() {
        sync.last_error = Some("Sync failed; inspect host diagnostics".into());
    }
    sync.current_cursor_summary = None;
    if let Some(progress) = &mut sync.progress {
        progress.message = "Syncing mail".into();
    }
}

fn sanitize_feature_health(health: &mut mxr_protocol::FeatureHealthReport) {
    let mxr_protocol::FeatureHealthReport {
        search,
        semantic,
        summarize,
        relationship_profile,
        commitments,
        draft_assist,
        voice_match,
        humanizer,
    } = health;
    for feature in [
        search,
        semantic,
        summarize,
        relationship_profile,
        commitments,
        draft_assist,
        voice_match,
        humanizer,
    ] {
        if let mxr_protocol::FeatureHealth::Degraded { reason } = feature {
            *reason = "Degraded; inspect host diagnostics".into();
        }
    }
}

fn sanitize_mutation(result: &mut mxr_protocol::MutationResultData) {
    for account in &mut result.accounts {
        if account.error.is_some() {
            account.error = Some("Mail mutation failed; inspect host diagnostics".into());
        }
    }
}

fn sanitize_job(job: &mut mxr_protocol::JobData) {
    if job.error.is_some() {
        job.error = Some("Mail job failed; inspect host diagnostics".into());
    }
    for failure in &mut job.failures {
        failure.error = "Mail mutation failed; inspect host diagnostics".into();
    }
    if let Some(result) = &mut job.result {
        sanitize_mutation(result);
    }
}

fn sanitize_result(result: HandlerResult) -> HandlerResult {
    result.map_err(|error| sanitize_error(error.into_response()))
}
fn sanitize_error(response: mxr_protocol::Response) -> super::HandlerError {
    use mxr_protocol::{IpcErrorKind, Response};
    if let Response::Error { code, kind, .. } = &response {
        if matches!(
            code.as_str(),
            "remote_path_backed_draft"
                | "draft_revision_conflict"
                | "send_outcome_unknown"
                | "send_not_accepted"
                | "send_not_scheduled"
                | "commitment_not_found"
                | "commitment_not_resolved"
        ) {
            return super::HandlerError::RemoteResponse(Box::new(response));
        }
        if *kind == IpcErrorKind::NotFound {
            return super::HandlerError::RemoteResponse(Box::new(Response::error_kinded(
                "Requested remote mail or draft was not found",
                IpcErrorKind::NotFound,
            )));
        }
    }
    super::HandlerError::RemoteResponse(Box::new(Response::error_kinded("Remote operation failed; retain the original workspace and operation identity, query its outcome before retrying a send, and inspect host diagnostics", IpcErrorKind::InvalidRequest)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn token_peer_cannot_inspect_or_mutate_local_authority() {
        let state = AppState::in_memory().await.unwrap();
        let peer = PeerInfo {
            auth: PeerAuth::TokenRequired,
        };
        for request in [
            RemoteRequest::Status,
            RemoteRequest::Sessions,
            RemoteRequest::Drain {
                dry_run: false,
                deadline_seconds: 5,
            },
            RemoteRequest::ResumeHosting,
            RemoteRequest::Pairings,
            RemoteRequest::Clients,
            RemoteRequest::ApprovePairing {
                request_id: "missing".into(),
                dry_run: true,
            },
            RemoteRequest::RevokeClient {
                client_id: "missing".into(),
                dry_run: false,
            },
        ] {
            assert!(handle(&state, &peer, &request).await.is_err());
        }
        assert!(state
            .store
            .remote_authority_status()
            .await
            .unwrap()
            .host_id
            .is_none());
    }
    #[tokio::test]
    async fn inspection_has_no_credential_or_activity_fields() {
        let state = AppState::in_memory().await.unwrap();
        let response = handle(&state, &PeerInfo::local(), &RemoteRequest::Status)
            .await
            .unwrap();
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("hosting_available\":true"));
        assert!(!json.contains("secret"));
        assert!(!json.contains("verifier"));
    }
}
