use super::HandlerError;
use crate::state::AppState;
use mxr_config::AgentProfileConfig;
use mxr_core::AccountId;
pub(super) async fn account_id_allowed(
    state: &AppState,
    profile: &AgentProfileConfig,
    account_id: &AccountId,
) -> Result<bool, String> {
    let account_id_token = account_id.as_str();
    if account_token_allowed(profile, &account_id_token) {
        return Ok(true);
    }

    let Some(account) = state
        .store
        .get_account(account_id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(false);
    };

    if account_token_allowed(profile, &account.email) {
        return Ok(true);
    }
    if let Some(sync) = &account.sync_backend {
        if account_token_allowed(profile, &sync.config_key) {
            return Ok(true);
        }
    }
    if let Some(send) = &account.send_backend {
        if account_token_allowed(profile, &send.config_key) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) async fn allowed_accounts(
    state: &AppState,
    profile: &AgentProfileConfig,
) -> Result<Vec<AccountId>, String> {
    let mut allowed = Vec::new();
    for account in state
        .store
        .list_accounts()
        .await
        .map_err(|e| e.to_string())?
    {
        if account.enabled && account_id_allowed(state, profile, &account.id).await? {
            allowed.push(account.id);
        }
    }
    Ok(allowed)
}

pub(super) async fn allowed_cached_accounts(
    state: &AppState,
    profile: &AgentProfileConfig,
) -> Result<Vec<AccountId>, String> {
    let mut allowed = Vec::new();
    for account in state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| e.to_string())?
    {
        if account_id_allowed(state, profile, &account.id).await? {
            allowed.push(account.id);
        }
    }
    Ok(allowed)
}

pub(super) fn account_token_allowed(profile: &AgentProfileConfig, token: &str) -> bool {
    profile
        .allowed_accounts
        .iter()
        .any(|allowed| allowed == token || allowed.eq_ignore_ascii_case(token))
}

pub(super) async fn scoped_accounts(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<Vec<AccountId>, HandlerError> {
    Ok(match account_id {
        Some(id) => vec![id.clone()],
        None => state
            .store
            .list_accounts()
            .await?
            .into_iter()
            .filter(|account| account.enabled)
            .map(|account| account.id)
            .collect(),
    })
}

pub(super) async fn scoped_cached_accounts(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<Vec<AccountId>, HandlerError> {
    Ok(match account_id {
        Some(id) => vec![id.clone()],
        None => state
            .store
            .list_cached_mail_accounts()
            .await?
            .into_iter()
            .map(|account| account.id)
            .collect(),
    })
}
