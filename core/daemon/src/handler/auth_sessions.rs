use super::account_config::{resolve_gmail_credentials, upsert_account_config};
use super::{HandlerError, HandlerResult};
use crate::state::{
    AppState, AuthCodeExchange, AuthCodeExchangeRequest, AuthCodeGrant, AuthSessionRuntime,
};
use base64::Engine as _;
use mxr_protocol::{
    AccountConfigData, AccountSyncConfigData, AuthCodeData, AuthFlowData, AuthSessionData,
    AuthSessionId, AuthSessionStateData, ResponseData,
};
use parking_lot::Mutex as ParkingMutex;
use sha2::{Digest, Sha256};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use yup_oauth2::authenticator_delegate::{
    DeviceAuthResponse, DeviceFlowDelegate, InstalledFlowDelegate,
};

pub(super) async fn start_auth_session(
    state: &Arc<AppState>,
    account: AccountConfigData,
    reauthorize: bool,
    requested_flow: AuthFlowData,
    redirect_port: Option<u16>,
) -> HandlerResult {
    if redirect_port.is_some() && !matches!(account.sync, Some(AccountSyncConfigData::Gmail { .. }))
    {
        return Err(HandlerError::InvalidRequest(
            "A redirect port applies only to Gmail sign-in.".into(),
        ));
    }
    match account.sync.clone() {
        Some(AccountSyncConfigData::Gmail {
            credential_source,
            client_id,
            client_secret,
            token_ref,
        }) => {
            start_gmail_auth_session(GmailAuthSessionRequest {
                state,
                account,
                reauthorize,
                requested_flow,
                redirect_port,
                credential_source,
                client_id,
                client_secret,
                token_ref,
            })
            .await
        }
        Some(AccountSyncConfigData::OutlookPersonal {
            client_id,
            token_ref,
        }) => {
            start_outlook_auth_session(
                state,
                account,
                reauthorize,
                client_id,
                token_ref,
                mxr_provider_outlook::OutlookTenant::Personal,
            )
            .await
        }
        Some(AccountSyncConfigData::OutlookWork {
            client_id,
            token_ref,
        }) => {
            start_outlook_auth_session(
                state,
                account,
                reauthorize,
                client_id,
                token_ref,
                mxr_provider_outlook::OutlookTenant::Work,
            )
            .await
        }
        _ => Err("auth sessions are only available for Gmail and Outlook accounts".into()),
    }
}

struct GmailAuthSessionRequest<'a> {
    state: &'a Arc<AppState>,
    account: AccountConfigData,
    reauthorize: bool,
    requested_flow: AuthFlowData,
    redirect_port: Option<u16>,
    credential_source: mxr_protocol::GmailCredentialSourceData,
    client_id: String,
    client_secret: Option<String>,
    token_ref: String,
}

async fn start_gmail_auth_session(request: GmailAuthSessionRequest<'_>) -> HandlerResult {
    let GmailAuthSessionRequest {
        state,
        account,
        reauthorize,
        requested_flow,
        redirect_port,
        credential_source,
        client_id,
        client_secret,
        token_ref,
    } = request;
    let (client_id, client_secret) =
        resolve_gmail_credentials(credential_source, client_id, client_secret)?;
    if let Some(port) = redirect_port {
        return start_gmail_code_session(GmailCodeSessionRequest {
            state,
            account,
            reauthorize,
            port,
            client_id,
            client_secret,
            token_ref,
        })
        .await;
    }
    // The daemon has no controlling terminal, so `AuthFlow::auto_detect()` here
    // would always pick the device-code flow, and Google then rejects our Desktop
    // OAuth client with "invalid_client: Invalid client type". Clients resolve
    // `Auto` themselves; any residual `Auto` falls back to the loopback flow.
    let flow = match requested_flow {
        AuthFlowData::Auto | AuthFlowData::Installed => {
            mxr_provider_gmail::auth::AuthFlow::Installed
        }
        AuthFlowData::Device => mxr_provider_gmail::auth::AuthFlow::Device,
    };
    let flow_data = auth_flow_data(flow);
    let session_id = AuthSessionId(uuid::Uuid::now_v7().to_string());
    let session = AuthSessionData {
        session_id: session_id.clone(),
        state: AuthSessionStateData::Starting,
        flow: flow_data,
        account_key: account.key.clone(),
        auth_url: None,
        user_code: None,
        verification_uri: None,
        expires_at_unix: None,
        poll_interval_secs: None,
        message: Some("Starting Gmail authorization.".into()),
        error: None,
    };
    let status = Arc::new(ParkingMutex::new(session.clone()));
    let task_status = status.clone();
    let task_session_id = session_id.clone();

    let handle = tokio::spawn(async move {
        let mut auth = crate::provider_credentials::gmail_auth(client_id, client_secret, token_ref);
        let auth_result = if reauthorize {
            auth.interactive_auth_with_delegates(
                flow,
                Some(Box::new(SessionInstalledDelegate {
                    status: task_status.clone(),
                })),
                Some(Box::new(SessionDeviceDelegate {
                    status: task_status.clone(),
                })),
            )
            .await
        } else {
            match auth.load_usable().await {
                Ok(()) => Ok(()),
                Err(_) => {
                    auth.interactive_auth_with_delegates(
                        flow,
                        Some(Box::new(SessionInstalledDelegate {
                            status: task_status.clone(),
                        })),
                        Some(Box::new(SessionDeviceDelegate {
                            status: task_status.clone(),
                        })),
                    )
                    .await
                }
            }
        };

        update_session(&task_status, |session| match auth_result {
            Ok(()) => {
                session.state = AuthSessionStateData::Authorized;
                session.message = Some("Gmail authorization completed.".into());
                session.error = None;
            }
            Err(error) => {
                session.state = AuthSessionStateData::Failed;
                session.message = None;
                session.error = Some(super::account_config::friendly_gmail_auth_error(
                    &error.to_string(),
                ));
            }
        });
        tracing::debug!(session_id = %task_session_id.0, "auth session task finished");
    });

    insert_auth_session(
        state,
        session_id,
        AuthSessionRuntime {
            account,
            status,
            handle,
            code_grant: None,
            owner: caller_owner(),
        },
    );

    Ok(ResponseData::AuthSession { session })
}

const CODE_SESSION_TTL_SECS: i64 = 600;

struct GmailCodeSessionRequest<'a> {
    state: &'a Arc<AppState>,
    account: AccountConfigData,
    reauthorize: bool,
    port: u16,
    client_id: String,
    client_secret: String,
    token_ref: String,
}

async fn start_gmail_code_session(request: GmailCodeSessionRequest<'_>) -> HandlerResult {
    let GmailCodeSessionRequest {
        state,
        account,
        reauthorize,
        port,
        client_id,
        client_secret,
        token_ref,
    } = request;
    if port == 0 {
        return Err(HandlerError::InvalidRequest(
            "The redirect port must be between 1 and 65535.".into(),
        ));
    }
    let session_id = AuthSessionId(uuid::Uuid::now_v7().to_string());
    let mut session = AuthSessionData {
        session_id: session_id.clone(),
        state: AuthSessionStateData::WaitingForUser,
        flow: AuthFlowData::Installed,
        account_key: account.key.clone(),
        auth_url: None,
        user_code: None,
        verification_uri: None,
        expires_at_unix: None,
        poll_interval_secs: None,
        message: Some("Open the Google authorization URL.".into()),
        error: None,
    };

    if !reauthorize {
        let mut existing = crate::provider_credentials::gmail_auth(
            client_id.clone(),
            client_secret.clone(),
            token_ref.clone(),
        );
        if existing.load_usable().await.is_ok() {
            session.state = AuthSessionStateData::Authorized;
            session.message = Some("Gmail authorization completed.".into());
            insert_auth_session(
                state,
                session_id,
                AuthSessionRuntime {
                    account,
                    status: Arc::new(ParkingMutex::new(session.clone())),
                    handle: tokio::spawn(async {}),
                    code_grant: None,
                    owner: caller_owner(),
                },
            );
            return Ok(ResponseData::AuthSession { session });
        }
    }

    let redirect_uri = format!("http://127.0.0.1:{port}");
    let oauth_state = random_secret();
    let code_verifier = random_secret();
    let code_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(code_verifier.as_bytes()));
    let auth = crate::provider_credentials::gmail_auth(
        client_id.clone(),
        client_secret.clone(),
        token_ref.clone(),
    );
    let auth_url = auth
        .loopback_authorization_url(&mxr_provider_gmail::auth::LoopbackRequest {
            redirect_uri: &redirect_uri,
            state: &oauth_state,
            code_challenge: &code_challenge,
            login_hint: Some(&account.email),
        })
        .map_err(|error| error.to_string())?;
    let expires_at_unix = chrono::Utc::now().timestamp() + CODE_SESSION_TTL_SECS;
    session.auth_url = Some(auth_url);
    session.expires_at_unix = Some(expires_at_unix);

    let status = Arc::new(ParkingMutex::new(session.clone()));
    let expiry_status = status.clone();
    let handle = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(
            CODE_SESSION_TTL_SECS.unsigned_abs(),
        ))
        .await;
        update_session(&expiry_status, |session| {
            if session.state == AuthSessionStateData::WaitingForUser {
                session.state = AuthSessionStateData::Failed;
                session.message = None;
                session.error = Some("Gmail sign-in expired. Start over.".into());
            }
        });
    });

    insert_auth_session(
        state,
        session_id,
        AuthSessionRuntime {
            account,
            status,
            handle,
            code_grant: Some(AuthCodeGrant {
                state: oauth_state,
                code_verifier,
                redirect_uri,
                expires_at_unix,
                used: false,
                exchange: gmail_code_exchange(client_id, client_secret, token_ref),
            }),
            owner: caller_owner(),
        },
    );

    Ok(ResponseData::AuthSession { session })
}

fn gmail_code_exchange(
    client_id: String,
    client_secret: String,
    token_ref: String,
) -> AuthCodeExchange {
    Arc::new(move |request: AuthCodeExchangeRequest| {
        let mut auth = crate::provider_credentials::gmail_auth(
            client_id.clone(),
            client_secret.clone(),
            token_ref.clone(),
        );
        Box::pin(async move {
            auth.exchange_loopback_code(&mxr_provider_gmail::auth::LoopbackGrant {
                code: &request.code,
                redirect_uri: &request.redirect_uri,
                code_verifier: &request.code_verifier,
            })
            .await
            .map_err(|error| super::account_config::friendly_gmail_auth_error(&error.to_string()))
        }) as Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
    })
}

fn random_secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn caller_owner() -> Option<String> {
    super::remote::captured_proof().map(|proof| proof.client_id)
}

async fn start_outlook_auth_session(
    state: &Arc<AppState>,
    account: AccountConfigData,
    reauthorize: bool,
    client_id: Option<String>,
    token_ref: String,
    tenant: mxr_provider_outlook::OutlookTenant,
) -> HandlerResult {
    let client_id = client_id
        .or_else(|| mxr_provider_outlook::OutlookAuth::bundled_client_id().map(str::to_owned))
        .ok_or_else(|| {
            "no bundled Outlook client_id; rebuild with OUTLOOK_CLIENT_ID or provide one"
                .to_string()
        })?;
    let session_id = AuthSessionId(uuid::Uuid::now_v7().to_string());
    let session = AuthSessionData {
        session_id: session_id.clone(),
        state: AuthSessionStateData::Starting,
        flow: AuthFlowData::Device,
        account_key: account.key.clone(),
        auth_url: None,
        user_code: None,
        verification_uri: None,
        expires_at_unix: None,
        poll_interval_secs: None,
        message: Some("Starting Microsoft authorization.".into()),
        error: None,
    };
    let status = Arc::new(ParkingMutex::new(session.clone()));
    let task_status = status.clone();
    let task_session_id = session_id.clone();

    let handle = tokio::spawn(async move {
        let auth = crate::provider_credentials::outlook_auth(client_id, token_ref, tenant);
        let auth_result = async {
            if !reauthorize && auth.load_tokens().await?.is_some() {
                return Ok(());
            }

            let device = auth.start_device_flow().await?;
            update_session(&task_status, |session| {
                session.state = AuthSessionStateData::WaitingForUser;
                session.auth_url = device.verification_uri_complete.clone();
                session.user_code = Some(device.user_code.clone());
                session.verification_uri = Some(device.verification_uri.clone());
                session.expires_at_unix =
                    Some(chrono::Utc::now().timestamp() + device.expires_in as i64);
                session.poll_interval_secs = Some(device.interval.max(5));
                session.message = Some("Enter the Microsoft device code in a browser.".into());
                session.error = None;
            });
            let tokens = auth
                .poll_for_token(&device.device_code, device.interval)
                .await?;
            auth.save_tokens(&tokens).await?;
            Ok::<(), mxr_provider_outlook::OutlookError>(())
        }
        .await;

        update_session(&task_status, |session| match auth_result {
            Ok(()) => {
                session.state = AuthSessionStateData::Authorized;
                session.message = Some("Microsoft authorization completed.".into());
                session.error = None;
            }
            Err(error) => {
                session.state = AuthSessionStateData::Failed;
                session.message = None;
                session.error = Some(error.to_string());
            }
        });
        tracing::debug!(session_id = %task_session_id.0, "auth session task finished");
    });

    insert_auth_session(
        state,
        session_id,
        AuthSessionRuntime {
            account,
            status,
            handle,
            code_grant: None,
            owner: caller_owner(),
        },
    );

    Ok(ResponseData::AuthSession { session })
}

fn insert_auth_session(state: &AppState, session_id: AuthSessionId, runtime: AuthSessionRuntime) {
    const MAX_AUTH_SESSIONS: usize = 16;
    let mut sessions = state.auth_sessions.lock();
    while sessions.len() >= MAX_AUTH_SESSIONS {
        let evict = sessions
            .iter()
            .filter(|(_, entry)| entry.handle.is_finished())
            .min_by(|(a, _), (b, _)| a.0.cmp(&b.0))
            .map(|(id, _)| id.clone())
            .or_else(|| sessions.keys().min_by(|a, b| a.0.cmp(&b.0)).cloned());
        let Some(evict) = evict else {
            break;
        };
        if let Some(evicted) = sessions.remove(&evict) {
            evicted.handle.abort();
        }
    }
    sessions.insert(session_id, runtime);
}

pub(super) fn get_auth_session(state: &Arc<AppState>, session_id: &AuthSessionId) -> HandlerResult {
    get_auth_session_as(state, session_id, caller_owner())
}

fn get_auth_session_as(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
    caller: Option<String>,
) -> HandlerResult {
    let sessions = state.auth_sessions.lock();
    let runtime = owned_session(&sessions, session_id, caller.as_deref())?;
    let session = runtime.status.lock().clone();
    Ok(ResponseData::AuthSession { session })
}

fn owned_session<'a>(
    sessions: &'a std::collections::HashMap<AuthSessionId, AuthSessionRuntime>,
    session_id: &AuthSessionId,
    caller: Option<&str>,
) -> Result<&'a AuthSessionRuntime, HandlerError> {
    let Some(runtime) = sessions.get(session_id) else {
        return Err(format!("auth session '{}' not found", session_id.0).into());
    };
    if runtime.owner.as_deref() != caller {
        return Err(HandlerError::InvalidRequest(
            "This sign-in was started on another device.".into(),
        ));
    }
    Ok(runtime)
}

pub(super) fn cancel_auth_session(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
) -> HandlerResult {
    cancel_auth_session_as(state, session_id, caller_owner())
}

fn cancel_auth_session_as(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
    caller: Option<String>,
) -> HandlerResult {
    let runtime = {
        let mut sessions = state.auth_sessions.lock();
        owned_session(&sessions, session_id, caller.as_deref())?;
        sessions.remove(session_id)
    };
    let Some(runtime) = runtime else {
        return Err(format!("auth session '{}' not found", session_id.0).into());
    };
    runtime.handle.abort();
    update_session(&runtime.status, |session| {
        session.state = AuthSessionStateData::Cancelled;
        session.message = Some("Gmail authorization cancelled.".into());
        session.error = None;
    });
    let session = runtime.status.lock().clone();
    Ok(ResponseData::AuthSession { session })
}

pub(super) async fn complete_auth_session(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
    save_account: bool,
    authorization: Option<&AuthCodeData>,
) -> HandlerResult {
    complete_auth_session_as(
        state,
        session_id,
        save_account,
        authorization,
        caller_owner(),
    )
    .await
}

async fn complete_auth_session_as(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
    save_account: bool,
    authorization: Option<&AuthCodeData>,
    caller: Option<String>,
) -> HandlerResult {
    owned_session(&state.auth_sessions.lock(), session_id, caller.as_deref())?;
    if let Some(authorization) = authorization {
        submit_code(state, session_id, authorization).await?;
    }
    let (account, status) = {
        let sessions = state.auth_sessions.lock();
        let runtime = owned_session(&sessions, session_id, caller.as_deref())?;
        (runtime.account.clone(), runtime.status.clone())
    };

    if status.lock().state != AuthSessionStateData::Authorized {
        return Ok(ResponseData::AuthSession {
            session: status.lock().clone(),
        });
    }

    if save_account {
        let result = upsert_account_config(state, account, false).await;
        update_session(&status, |session| {
            if result.ok {
                session.message = Some(result.summary.clone());
                session.error = None;
            } else {
                session.state = AuthSessionStateData::Failed;
                session.message = None;
                session.error = Some(result.summary.clone());
            }
        });
    }

    let session = status.lock().clone();
    Ok(ResponseData::AuthSession { session })
}

async fn submit_code(
    state: &Arc<AppState>,
    session_id: &AuthSessionId,
    authorization: &AuthCodeData,
) -> Result<(), HandlerError> {
    let rejected = |status: &Arc<ParkingMutex<AuthSessionData>>, reason: &str| {
        update_session(status, |session| {
            session.state = AuthSessionStateData::Failed;
            session.message = None;
            session.error = Some(reason.to_string());
        });
        HandlerError::InvalidRequest(reason.to_string())
    };
    let (status, exchange, request) = {
        let mut sessions = state.auth_sessions.lock();
        let Some(runtime) = sessions.get_mut(session_id) else {
            return Err(format!("auth session '{}' not found", session_id.0).into());
        };
        let Some(grant) = runtime.code_grant.as_mut() else {
            return Err(HandlerError::InvalidRequest(
                "This sign-in does not accept an authorization code.".into(),
            ));
        };
        if grant.used {
            return Err(HandlerError::InvalidRequest(
                "This sign-in already used its authorization code. Start over.".into(),
            ));
        }
        grant.used = true;
        if chrono::Utc::now().timestamp() >= grant.expires_at_unix {
            return Err(rejected(
                &runtime.status,
                "Gmail sign-in expired. Start over.",
            ));
        }
        if !constant_time_eq::constant_time_eq(
            grant.state.as_bytes(),
            authorization.state.as_bytes(),
        ) {
            return Err(rejected(
                &runtime.status,
                "The Google reply does not match this sign-in. Start over.",
            ));
        }
        if authorization.code.trim().is_empty() {
            return Err(rejected(
                &runtime.status,
                "Google did not send an authorization code. Start over.",
            ));
        }
        update_session(&runtime.status, |session| {
            session.state = AuthSessionStateData::Starting;
            session.message = Some("Finishing Gmail authorization.".into());
            session.error = None;
        });
        (
            runtime.status.clone(),
            grant.exchange.clone(),
            AuthCodeExchangeRequest {
                code: authorization.code.clone(),
                redirect_uri: grant.redirect_uri.clone(),
                code_verifier: grant.code_verifier.clone(),
            },
        )
    };
    let result = exchange(request).await;
    update_session(&status, |session| match result {
        Ok(()) => {
            session.state = AuthSessionStateData::Authorized;
            session.message = Some("Gmail authorization completed.".into());
            session.error = None;
        }
        Err(error) => {
            session.state = AuthSessionStateData::Failed;
            session.message = None;
            session.error = Some(error);
        }
    });
    Ok(())
}

fn auth_flow_data(flow: mxr_provider_gmail::auth::AuthFlow) -> AuthFlowData {
    match flow {
        mxr_provider_gmail::auth::AuthFlow::Installed => AuthFlowData::Installed,
        mxr_provider_gmail::auth::AuthFlow::Device => AuthFlowData::Device,
    }
}

fn update_session(
    status: &Arc<ParkingMutex<AuthSessionData>>,
    update: impl FnOnce(&mut AuthSessionData),
) {
    let mut session = status.lock();
    update(&mut session);
}

struct SessionInstalledDelegate {
    status: Arc<ParkingMutex<AuthSessionData>>,
}

impl InstalledFlowDelegate for SessionInstalledDelegate {
    fn present_user_url<'a>(
        &'a self,
        url: &'a str,
        need_code: bool,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let status = self.status.clone();
        let auth_url = url.to_string();
        Box::pin(async move {
            update_session(&status, |session| {
                session.state = AuthSessionStateData::WaitingForUser;
                session.auth_url = Some(auth_url);
                session.message = Some("Open the Google authorization URL.".into());
                session.error = None;
            });
            if need_code {
                Err("manual installed-flow code entry is not supported by mxr auth sessions".into())
            } else {
                Ok(String::new())
            }
        })
    }
}

struct SessionDeviceDelegate {
    status: Arc<ParkingMutex<AuthSessionData>>,
}

impl DeviceFlowDelegate for SessionDeviceDelegate {
    fn present_user_code<'a>(
        &'a self,
        device_auth_resp: &'a DeviceAuthResponse,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        let status = self.status.clone();
        let user_code = device_auth_resp.user_code.clone();
        let verification_uri = device_auth_resp.verification_uri.clone();
        let expires_at_unix = device_auth_resp.expires_at.unix_timestamp();
        let poll_interval_secs = device_auth_resp.interval.as_secs();
        Box::pin(async move {
            update_session(&status, |session| {
                session.state = AuthSessionStateData::WaitingForUser;
                session.user_code = Some(user_code);
                session.verification_uri = Some(verification_uri);
                session.expires_at_unix = Some(expires_at_unix);
                session.poll_interval_secs = Some(poll_interval_secs);
                session.message = Some("Enter the Google device code in a browser.".into());
                session.error = None;
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gmail_account() -> AccountConfigData {
        AccountConfigData {
            key: "gmail-person@example.com".into(),
            name: "person@example.com".into(),
            email: "person@example.com".into(),
            enabled: true,
            sync: Some(AccountSyncConfigData::Gmail {
                credential_source: mxr_protocol::GmailCredentialSourceData::Custom,
                client_id: "synthetic-client".into(),
                client_secret: Some("synthetic-secret".into()),
                token_ref: "gmail-person%40example%2Ecom".into(),
            }),
            send: None,
            is_default: false,
            color: None,
            tag: None,
        }
    }

    struct Started {
        state: Arc<AppState>,
        session: AuthSessionData,
        oauth_state: String,
        exchanges: Arc<ParkingMutex<Vec<(String, String, String)>>>,
    }

    async fn started(owner: Option<&str>, outcome: Result<(), String>) -> Started {
        let state = Arc::new(AppState::in_memory_without_accounts().await.unwrap());
        let ResponseData::AuthSession { session } = start_auth_session(
            &state,
            gmail_account(),
            true,
            AuthFlowData::Auto,
            Some(53111),
        )
        .await
        .unwrap() else {
            panic!("expected an auth session");
        };
        let exchanges = Arc::new(ParkingMutex::new(Vec::new()));
        let recorded = exchanges.clone();
        let exchange: AuthCodeExchange = Arc::new(move |request: AuthCodeExchangeRequest| {
            recorded
                .lock()
                .push((request.code, request.redirect_uri, request.code_verifier));
            let outcome = outcome.clone();
            Box::pin(async move { outcome })
                as Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
        });
        let oauth_state = {
            let mut sessions = state.auth_sessions.lock();
            let grant = sessions
                .get_mut(&session.session_id)
                .and_then(|runtime| runtime.code_grant.as_mut())
                .unwrap();
            grant.exchange = exchange;
            let oauth_state = grant.state.clone();
            sessions.get_mut(&session.session_id).unwrap().owner = owner.map(str::to_owned);
            oauth_state
        };
        Started {
            state,
            session,
            oauth_state,
            exchanges,
        }
    }

    fn code(state: &str) -> AuthCodeData {
        AuthCodeData {
            code: "synthetic-code".into(),
            state: state.into(),
        }
    }

    async fn submit(
        started: &Started,
        authorization: &AuthCodeData,
        caller: Option<&str>,
    ) -> Result<AuthSessionData, String> {
        match complete_auth_session_as(
            &started.state,
            &started.session.session_id,
            false,
            Some(authorization),
            caller.map(str::to_owned),
        )
        .await
        {
            Ok(ResponseData::AuthSession { session }) => Ok(session),
            Ok(_) => Err("unexpected response".into()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn current(started: &Started) -> AuthSessionData {
        started.state.auth_sessions.lock()[&started.session.session_id]
            .status
            .lock()
            .clone()
    }

    #[tokio::test]
    async fn start_asks_google_to_return_to_the_callers_loopback_port_with_pkce() {
        let started = started(None, Ok(())).await;
        let url = url::Url::parse(started.session.auth_url.as_deref().unwrap()).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        let verifier = {
            let sessions = started.state.auth_sessions.lock();
            let grant = sessions[&started.session.session_id]
                .code_grant
                .as_ref()
                .unwrap();
            assert_eq!(grant.redirect_uri, "http://127.0.0.1:53111");
            grant.code_verifier.clone()
        };

        assert_eq!(started.session.state, AuthSessionStateData::WaitingForUser);
        assert_eq!(pairs["redirect_uri"], "http://127.0.0.1:53111");
        assert_eq!(pairs["state"], started.oauth_state);
        assert_eq!(started.oauth_state.len(), 64);
        assert_eq!(pairs["code_challenge_method"], "S256");
        assert_eq!(
            pairs["code_challenge"],
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(verifier.as_bytes()))
        );
        assert!(!pairs["code_challenge"].contains(&verifier));
        assert!(started.session.expires_at_unix.is_some());
    }

    #[tokio::test]
    async fn a_matching_code_is_exchanged_once_with_the_sessions_verifier() {
        let started = started(Some("phone"), Ok(())).await;

        let session = submit(&started, &code(&started.oauth_state), Some("phone"))
            .await
            .unwrap();

        assert_eq!(session.state, AuthSessionStateData::Authorized);
        let exchanges = started.exchanges.lock().clone();
        assert_eq!(exchanges.len(), 1);
        assert_eq!(exchanges[0].0, "synthetic-code");
        assert_eq!(exchanges[0].1, "http://127.0.0.1:53111");
        assert_eq!(exchanges[0].2.len(), 64);
    }

    #[tokio::test]
    async fn a_wrong_state_is_refused_and_burns_the_session() {
        let started = started(None, Ok(())).await;

        let error = submit(&started, &code("forged-state"), None)
            .await
            .unwrap_err();

        assert!(error.contains("does not match"), "{error}");
        assert_eq!(current(&started).state, AuthSessionStateData::Failed);
        let retry = submit(&started, &code(&started.oauth_state), None)
            .await
            .unwrap_err();
        assert!(retry.contains("already used"), "{retry}");
        assert!(started.exchanges.lock().is_empty());
    }

    #[tokio::test]
    async fn a_replayed_code_is_refused_after_success() {
        let started = started(None, Ok(())).await;
        submit(&started, &code(&started.oauth_state), None)
            .await
            .unwrap();

        let error = submit(&started, &code(&started.oauth_state), None)
            .await
            .unwrap_err();

        assert!(error.contains("already used"), "{error}");
        assert_eq!(started.exchanges.lock().len(), 1);
        assert_eq!(current(&started).state, AuthSessionStateData::Authorized);
    }

    #[tokio::test]
    async fn an_expired_session_refuses_the_code() {
        let started = started(None, Ok(())).await;
        started
            .state
            .auth_sessions
            .lock()
            .get_mut(&started.session.session_id)
            .and_then(|runtime| runtime.code_grant.as_mut())
            .unwrap()
            .expires_at_unix = chrono::Utc::now().timestamp() - 1;

        let error = submit(&started, &code(&started.oauth_state), None)
            .await
            .unwrap_err();

        assert!(error.contains("expired"), "{error}");
        assert_eq!(current(&started).state, AuthSessionStateData::Failed);
        assert!(started.exchanges.lock().is_empty());
    }

    #[tokio::test]
    async fn another_client_cannot_complete_the_session() {
        let started = started(Some("phone"), Ok(())).await;

        for caller in [Some("other-phone"), None] {
            let error = submit(&started, &code(&started.oauth_state), caller)
                .await
                .unwrap_err();
            assert!(error.contains("another device"), "{error}");
        }
        assert_eq!(
            current(&started).state,
            AuthSessionStateData::WaitingForUser
        );
        assert!(started.exchanges.lock().is_empty());

        let session = submit(&started, &code(&started.oauth_state), Some("phone"))
            .await
            .unwrap();
        assert_eq!(session.state, AuthSessionStateData::Authorized);
    }

    #[tokio::test]
    async fn a_failed_exchange_fails_the_session_with_the_reason() {
        let started = started(None, Err("Google refused the code.".into())).await;

        let session = submit(&started, &code(&started.oauth_state), None)
            .await
            .unwrap();

        assert_eq!(session.state, AuthSessionStateData::Failed);
        assert_eq!(session.error.as_deref(), Some("Google refused the code."));
    }

    #[tokio::test]
    async fn a_session_without_a_code_grant_refuses_a_code() {
        let state = Arc::new(AppState::in_memory_without_accounts().await.unwrap());
        let session_id = AuthSessionId("synthetic-device-session".into());
        let status = Arc::new(ParkingMutex::new(AuthSessionData {
            session_id: session_id.clone(),
            state: AuthSessionStateData::WaitingForUser,
            flow: AuthFlowData::Device,
            account_key: "gmail-person@example.com".into(),
            auth_url: None,
            user_code: Some("SYNTHETIC".into()),
            verification_uri: None,
            expires_at_unix: None,
            poll_interval_secs: None,
            message: None,
            error: None,
        }));
        insert_auth_session(
            &state,
            session_id.clone(),
            AuthSessionRuntime {
                account: gmail_account(),
                status,
                handle: tokio::spawn(async {}),
                code_grant: None,
                owner: None,
            },
        );

        let error = complete_auth_session_as(&state, &session_id, false, Some(&code("any")), None)
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("does not accept"), "{error}");
    }

    #[tokio::test]
    async fn redirect_ports_are_validated() {
        let state = Arc::new(AppState::in_memory_without_accounts().await.unwrap());
        let zero = start_auth_session(&state, gmail_account(), true, AuthFlowData::Auto, Some(0))
            .await
            .unwrap_err()
            .to_string();
        assert!(zero.contains("between 1 and 65535"), "{zero}");

        let mut outlook = gmail_account();
        outlook.sync = Some(AccountSyncConfigData::OutlookPersonal {
            client_id: Some("synthetic-client".into()),
            token_ref: "outlook-person".into(),
        });
        let error = start_auth_session(&state, outlook, true, AuthFlowData::Device, Some(53111))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("only to Gmail"), "{error}");
        assert!(state.auth_sessions.lock().is_empty());
    }
}
