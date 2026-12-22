use crate::ipc::ipc_call;
use mxr_client::types::{
    AccountConfigData, AccountOperationResult, AccountSyncConfigData, AuthSessionData,
    AuthSessionId,
};
use mxr_client::{ops, Mxr, Operation};
use mxr_config::socket_path as config_socket_path;
use mxr_core::MxrError;

pub(crate) fn selected_daemon_target() -> anyhow::Result<mxr_client::SelectedDaemonTarget> {
    mxr_client::SelectedDaemonTarget::resolve(config_socket_path(), || {
        mxr_config::resolve_daemon_token(false).map_err(std::io::Error::other)
    })
    .map_err(anyhow::Error::new)
}

pub(crate) async fn request_account_operation(
    bg: &Mxr,
    request: impl Operation<Output = AccountOperationResult>,
) -> Result<AccountOperationResult, MxrError> {
    ipc_call(bg, request).await
}

pub(crate) async fn ipc_start_auth_session(
    bg: &Mxr,
    account: AccountConfigData,
    reauthorize: bool,
) -> Result<AuthSessionData, MxrError> {
    ipc_call(
        bg,
        ops::StartAuthSession {
            account,
            reauthorize,
            flow: mxr_client::types::AuthFlowData::Device,
            redirect_port: None,
        },
    )
    .await
}

pub(crate) async fn ipc_get_auth_session(
    bg: &Mxr,
    session_id: AuthSessionId,
) -> Result<AuthSessionData, MxrError> {
    ipc_call(bg, ops::GetAuthSession { session_id }).await
}

pub(crate) async fn run_account_save_workflow(
    bg: &Mxr,
    account: AccountConfigData,
) -> Result<AccountOperationResult, MxrError> {
    let mut result = if matches!(
        account.sync,
        Some(
            AccountSyncConfigData::Gmail { .. }
                | AccountSyncConfigData::OutlookPersonal { .. }
                | AccountSyncConfigData::OutlookWork { .. }
        )
    ) {
        request_account_operation(
            bg,
            ops::AuthorizeAccountConfig {
                account: account.clone(),
                reauthorize: false,
            },
        )
        .await?
    } else {
        empty_account_operation_result()
    };

    if result.auth.as_ref().is_some_and(|step| !step.ok) {
        return Ok(result);
    }

    let save_result = request_account_operation(
        bg,
        ops::UpsertAccountConfig {
            account: account.clone(),
        },
    )
    .await?;
    merge_account_operation_result(&mut result, save_result);

    if result.save.as_ref().is_some_and(|step| !step.ok) {
        return Ok(result);
    }

    let test_result = request_account_operation(bg, ops::TestAccountConfig { account }).await?;
    merge_account_operation_result(&mut result, test_result);

    Ok(result)
}

pub(crate) async fn run_post_auth_save_workflow(
    bg: &Mxr,
    account: AccountConfigData,
) -> Result<AccountOperationResult, MxrError> {
    let mut result = empty_account_operation_result();
    result.auth = Some(mxr_client::types::AccountOperationStep {
        ok: true,
        detail: String::new(),
    });

    let save_result = request_account_operation(
        bg,
        ops::UpsertAccountConfig {
            account: account.clone(),
        },
    )
    .await?;
    merge_account_operation_result(&mut result, save_result);

    if result.save.as_ref().is_some_and(|step| !step.ok) {
        return Ok(result);
    }

    let test_result = request_account_operation(bg, ops::TestAccountConfig { account }).await?;
    merge_account_operation_result(&mut result, test_result);

    Ok(result)
}

pub(crate) fn empty_account_operation_result() -> AccountOperationResult {
    AccountOperationResult {
        ok: true,
        saved: false,
        summary: String::new(),
        save: None,
        auth: None,
        sync: None,
        send: None,
        device_code_url: None,
        device_code_user_code: None,
        tls_cert_sha256: None,
    }
}

pub(crate) fn merge_account_operation_result(
    base: &mut AccountOperationResult,
    next: AccountOperationResult,
) {
    base.ok &= next.ok;
    base.saved |= next.saved;
    if !next.summary.is_empty() {
        if base.summary.is_empty() {
            base.summary = next.summary;
        } else {
            base.summary = format!("{} | {}", base.summary, next.summary);
        }
    }
    if next.save.is_some() {
        base.save = next.save;
    }
    if next.auth.is_some() {
        base.auth = next.auth;
    }
    if next.sync.is_some() {
        base.sync = next.sync;
    }
    if next.send.is_some() {
        base.send = next.send;
    }
    if next.tls_cert_sha256.is_some() {
        base.tls_cert_sha256 = next.tls_cert_sha256;
    }
}
