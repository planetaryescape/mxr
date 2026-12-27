use crate::state::AppState;
use mxr_core::provider::MailSyncProvider;
use mxr_protocol::*;
use std::sync::Arc;

pub(super) async fn list_runtime_accounts(
    state: &AppState,
) -> Result<Vec<AccountSummaryData>, String> {
    use std::collections::BTreeMap;

    let config = state.config_snapshot();
    let default_config_key = config.general.default_account.clone();
    let runtime_ids = state.runtime_account_ids();
    let restored = state
        .store
        .is_restored_workspace()
        .await
        .map_err(|e| e.to_string())?;
    let default_account_id = state.default_account_id_opt();
    let runtime_accounts = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| e.to_string())?;

    let mut accounts: BTreeMap<String, AccountSummaryData> = BTreeMap::new();

    for account in runtime_accounts
        .into_iter()
        .filter(|account| restored || runtime_ids.iter().any(|id| id == &account.id))
    {
        let key = account
            .sync_backend
            .as_ref()
            .map(|backend| backend.config_key.clone())
            .or_else(|| {
                account
                    .send_backend
                    .as_ref()
                    .map(|backend| backend.config_key.clone())
            });
        let sync_kind = account
            .sync_backend
            .as_ref()
            .map(|backend| provider_kind_label(&backend.provider_kind).to_string());
        let send_kind = account
            .send_backend
            .as_ref()
            .map(|backend| provider_kind_label(&backend.provider_kind).to_string());
        let provider_kind = sync_kind
            .clone()
            .or_else(|| send_kind.clone())
            .unwrap_or_else(|| "unknown".to_string());
        let mut capabilities = state
            .get_provider(Some(&account.id))
            .map(|provider| AccountCapabilitiesData::from(provider.capabilities()))
            .unwrap_or_default();
        capabilities.supports_send = send_kind.is_some();
        capabilities.supports_server_drafts = state
            .get_provider(Some(&account.id))
            .is_ok_and(|provider| provider.supports_mailbox_drafts())
            || state
                .send_provider_for_account(&account.id)
                .is_ok_and(|provider| provider.supports_server_drafts());
        let map_key = key.clone().unwrap_or_else(|| account.id.to_string());

        accounts.insert(
            map_key,
            AccountSummaryData {
                account_id: account.id.clone(),
                key,
                name: account.name,
                email: account.email,
                provider_kind,
                sync_kind,
                send_kind,
                enabled: account.enabled,
                is_default: default_account_id.as_ref() == Some(&account.id),
                source: AccountSourceData::Runtime,
                editable: AccountEditModeData::RuntimeOnly,
                sync: None,
                send: None,
                capabilities,
                identity: None,
            },
        );
    }

    for (key, account) in config.accounts {
        let account_id = config_account_id(&key, &account);
        let summary = accounts
            .entry(key.clone())
            .or_insert_with(|| AccountSummaryData {
                account_id: account_id.clone(),
                key: Some(key.clone()),
                name: account.name.clone(),
                email: account.email.clone(),
                provider_kind: account_primary_provider_kind(&account),
                sync_kind: account.sync.as_ref().map(config_sync_kind_label),
                send_kind: account.send.as_ref().map(config_send_kind_label),
                enabled: account.enabled,
                is_default: false,
                source: AccountSourceData::Config,
                editable: AccountEditModeData::Full,
                sync: None,
                send: None,
                capabilities: config_account_capabilities(&account),
                identity: None,
            });

        summary.account_id = account_id;
        summary.key = Some(key.clone());
        summary.name = account.name.clone();
        summary.email = account.email.clone();
        summary.provider_kind = account_primary_provider_kind(&account);
        summary.sync_kind = account.sync.as_ref().map(config_sync_kind_label);
        summary.send_kind = account.send.as_ref().map(config_send_kind_label);
        summary.enabled = account.enabled;
        summary.sync = account.sync.clone().map(sync_config_to_data);
        summary.send = account.send.clone().map(send_config_to_data);
        summary.is_default = default_config_key.as_deref() == Some(key.as_str());
        summary.source = match summary.source {
            AccountSourceData::Runtime => AccountSourceData::Both,
            _ => AccountSourceData::Config,
        };
        summary.editable = AccountEditModeData::Full;
        summary.capabilities = state.get_provider(Some(&summary.account_id)).map_or_else(
            |_| config_account_capabilities(&account),
            |provider| AccountCapabilitiesData::from(provider.capabilities()),
        );
        summary.capabilities.supports_send = summary.send_kind.is_some();
        summary.capabilities.supports_server_drafts = state
            .get_provider(Some(&summary.account_id))
            .is_ok_and(|provider| provider.supports_mailbox_drafts())
            || state
                .send_provider_for_account(&summary.account_id)
                .is_ok_and(|provider| provider.supports_server_drafts());
    }

    let mut accounts = accounts.into_values().collect::<Vec<_>>();
    let identities = crate::account_identity::resolve_for_state(state)
        .await?
        .resolved;
    for account in &mut accounts {
        account.identity = identities
            .iter()
            .find(|resolved| resolved.account_id == account.account_id)
            .map(|resolved| resolved.identity.clone());
    }
    if restored {
        for account in &mut accounts {
            if !account.enabled || state.is_restore_pending() {
                account.capabilities = AccountCapabilitiesData::default();
            }
        }
    }
    accounts.sort_by(|left, right| {
        right
            .is_default
            .cmp(&left.is_default)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.email.to_lowercase().cmp(&right.email.to_lowercase()))
    });
    Ok(accounts)
}

pub fn list_account_configs() -> Result<Vec<AccountConfigData>, String> {
    let config = mxr_config::load_config().map_err(|e| e.to_string())?;
    let default_account = config.general.default_account.clone();
    let mut accounts = config
        .accounts
        .into_iter()
        .map(|(key, account)| AccountConfigData {
            is_default: default_account.as_deref() == Some(key.as_str()),
            color: crate::account_identity::config_color(&account),
            key,
            name: account.name,
            email: account.email,
            enabled: account.enabled,
            sync: account.sync.map(sync_config_to_data),
            send: account.send.map(send_config_to_data),
            tag: account.tag,
        })
        .collect::<Vec<_>>();
    accounts.sort_by(|left, right| left.key.cmp(&right.key));
    Ok(accounts)
}

pub(super) async fn upsert_account_config(
    state: &Arc<AppState>,
    account: AccountConfigData,
    reveal_holder: bool,
) -> AccountOperationResult {
    if let Err(error) = crate::account_identity::refuse_unknown_colour(account.color) {
        return account_operation_result(
            false,
            format!("Failed to save account '{}'.", account.key),
            Some(account_step(false, error)),
            None,
            None,
            None,
        );
    }
    let save_result = save_account_config(state, &account, reveal_holder).await;
    match save_result {
        Ok(save_detail) => match state.reload_accounts_from_disk().await {
            Ok(()) => account_operation_result(
                true,
                format!("Saved account '{}' and reloaded runtime.", account.key),
                Some(account_step(
                    true,
                    format!("{save_detail} Runtime reloaded."),
                )),
                None,
                None,
                None,
            ),
            Err(error) => saved_but_not_applied(
                format!(
                    "Saved account '{}' but failed to reload runtime.",
                    account.key
                ),
                account_step(false, format!("{save_detail} Reload failed: {error}")),
            ),
        },
        Err(error) => account_operation_result(
            false,
            format!("Failed to save account '{}'.", account.key),
            Some(account_step(false, error)),
            None,
            None,
            None,
        ),
    }
}

fn write_config_as_written<T>(
    apply: impl FnOnce(&mut mxr_config::MxrConfig) -> Result<T, String>,
) -> Result<T, String> {
    let _file = mxr_config::lock_config_file().map_err(|e| e.to_string())?;
    let mut config = mxr_config::load_config_as_written().map_err(|e| e.to_string())?;
    let out = apply(&mut config)?;
    mxr_config::save_config(&config).map_err(|e| e.to_string())?;
    Ok(out)
}

fn apply_default_toggle(
    config: &mut mxr_config::MxrConfig,
    key: &str,
    requested: bool,
    effective_default: Option<&str>,
) {
    if requested && effective_default != Some(key) {
        config.general.default_account = Some(key.to_string());
    } else if effective_default.is_none() {
        // No default anywhere: the first account saved becomes it.
        config.general.default_account = Some(key.to_string());
    }
}

async fn save_account_config(
    state: &Arc<AppState>,
    account: &AccountConfigData,
    reveal_holder: bool,
) -> Result<String, String> {
    let _writing = state.config_write.lock().await;
    let snapshot = mxr_config::load_config_as_written().map_err(|e| e.to_string())?;

    if let Some(raw_tag) = account.tag.as_deref() {
        let tag = mxr_core::parse_account_tag(raw_tag).map_err(|e| e.to_string())?;
        let existing_id = snapshot
            .accounts
            .get(&account.key)
            .map(|existing| config_account_id(&account.key, existing));
        let resolved = crate::account_identity::resolve_from_store(&state.store, &snapshot)
            .await?
            .resolved;
        let others: Vec<_> = resolved
            .into_iter()
            .filter(|other| Some(&other.account_id) != existing_id.as_ref())
            .collect();
        let configured = crate::account_identity::configured_tags(&snapshot, &account.key);
        if let Some(holder) = crate::account_identity::tag_holder(&tag, &others, &configured) {
            return Err(crate::account_identity::clash_message(
                &tag,
                holder,
                reveal_holder,
            ));
        }
    }

    write_config_as_written(|config| {
        let effective_default = {
            let mut effective = config.clone();
            mxr_config::apply_env_overrides(&mut effective);
            effective.general.default_account
        };
        persist_account_passwords(account).map_err(|e| e.to_string())?;

        let existing = config.accounts.get(&account.key).cloned();
        let color = account
            .color
            .map(|color| color.as_str().to_string())
            .or_else(|| {
                existing
                    .as_ref()
                    .and_then(|existing| existing.color.clone())
            });
        let tag = match account.tag.as_deref() {
            Some(raw_tag) => Some(mxr_core::parse_account_tag(raw_tag).map_err(|e| e.to_string())?),
            None => existing.as_ref().and_then(|existing| existing.tag.clone()),
        };
        config.accounts.insert(
            account.key.clone(),
            mxr_config::AccountConfig {
                name: account.name.clone(),
                email: account.email.clone(),
                enabled: account.enabled,
                sync: account
                    .sync
                    .clone()
                    .map(|sync| {
                        sync_data_to_config(
                            sync,
                            existing.as_ref().and_then(|acct| acct.sync.as_ref()),
                        )
                    })
                    .transpose()?,
                send: account.send.clone().map(send_data_to_config).transpose()?,
                color,
                tag,
            },
        );
        apply_default_toggle(
            config,
            &account.key,
            account.is_default,
            effective_default.as_deref(),
        );
        Ok(format!("Saved account '{}' to config.", account.key))
    })
}

pub(super) async fn set_account_identity(
    state: &Arc<AppState>,
    key: &str,
    color: Option<mxr_core::AccountColor>,
    tag: Option<&str>,
    dry_run: bool,
    reveal_holder: bool,
) -> AccountOperationResult {
    let failed = |message: String| {
        account_operation_result(
            false,
            format!("Failed to set identity for account '{key}'."),
            Some(account_step(false, message)),
            None,
            None,
            None,
        )
    };
    let tag = match tag.map(mxr_core::parse_account_tag).transpose() {
        Ok(tag) => tag,
        Err(error) => return failed(error.to_string()),
    };
    let config = match mxr_config::load_config_as_written() {
        Ok(config) => config,
        Err(error) => return failed(error.to_string()),
    };
    let change =
        match plan_identity(state, &config, key, color, tag.as_deref(), reveal_holder).await {
            Ok(change) => change,
            Err(message) => return failed(message),
        };
    if dry_run {
        return account_operation_result(
            true,
            format!("Would set identity for account '{key}' ({change})."),
            Some(account_step(true, "Dry run only; no changes made.".into())),
            None,
            None,
            None,
        );
    }

    let save_result = async {
        let _writing = state.config_write.lock().await;
        let snapshot = mxr_config::load_config_as_written().map_err(|e| e.to_string())?;
        let change =
            plan_identity(state, &snapshot, key, color, tag.as_deref(), reveal_holder).await?;
        write_config_as_written(|config| {
            crate::account_identity::set_identity_in_config(config, key, color, tag.as_deref())
        })?;
        Ok::<_, String>(change)
    }
    .await;
    let change = match save_result {
        Ok(change) => change,
        Err(error) => return failed(error),
    };
    match state.reload_accounts_from_disk().await {
        Ok(()) => account_operation_result(
            true,
            format!("Set identity for account '{key}' ({change})."),
            Some(account_step(
                true,
                "Config saved and daemon runtime reloaded.".into(),
            )),
            None,
            None,
            None,
        ),
        Err(error) => saved_but_not_applied(
            format!("Saved identity for account '{key}' but failed to reload runtime."),
            account_step(false, error),
        ),
    }
}

async fn plan_identity(
    state: &Arc<AppState>,
    config: &mxr_config::MxrConfig,
    key: &str,
    color: Option<mxr_core::AccountColor>,
    tag: Option<&str>,
    reveal_holder: bool,
) -> Result<String, String> {
    let account = config
        .accounts
        .get(key)
        .ok_or_else(|| format!("Account '{key}' not found"))?;
    let account_id = config_account_id(key, account);
    let resolution = crate::account_identity::resolve_from_store(&state.store, config).await?;
    let current = resolution
        .resolved
        .iter()
        .find(|resolved| resolved.account_id == account_id)
        .ok_or_else(|| format!("Account '{key}' has no identity yet"))?;
    let others: Vec<_> = resolution
        .resolved
        .iter()
        .filter(|resolved| resolved.account_id != account_id)
        .cloned()
        .collect();
    let configured = crate::account_identity::configured_tags(config, key);
    let (before, after) = crate::account_identity::plan_identity_change(
        current,
        color,
        tag,
        &others,
        &configured,
        reveal_holder,
    )?;
    Ok(format!(
        "before: tag {}, colour {}; after: tag {}, colour {}",
        before.tag, before.color, after.tag, after.color
    ))
}

pub(super) async fn set_default_account(state: &Arc<AppState>, key: &str) -> Result<(), String> {
    let _writing = state.config_write.lock().await;
    write_config_as_written(|config| {
        if !config.accounts.contains_key(key) {
            return Err(format!("Account '{key}' cannot be set as default"));
        }
        config.general.default_account = Some(key.to_string());
        Ok(())
    })
}

pub(super) async fn remove_account_config(
    state: &Arc<AppState>,
    key: &str,
    purge_local_data: bool,
    dry_run: bool,
) -> AccountOperationResult {
    let config = match mxr_config::load_config() {
        Ok(config) => config,
        Err(error) => {
            return account_operation_result(
                false,
                format!("Failed to remove account '{key}'."),
                Some(account_step(false, error.to_string())),
                None,
                None,
                None,
            )
        }
    };
    let Some(account) = config.accounts.get(key).cloned() else {
        return account_operation_result(
            false,
            format!("Account '{key}' not found."),
            Some(account_step(false, format!("Account '{key}' not found."))),
            None,
            None,
            None,
        );
    };

    let account_id = config_account_id(key, &account);
    let message_ids = match state.store.list_message_ids_by_account(&account_id).await {
        Ok(message_ids) => message_ids,
        Err(error) => {
            return account_operation_result(
                false,
                format!("Failed to inspect cached mail for account '{key}'."),
                Some(account_step(false, error.to_string())),
                None,
                None,
                None,
            )
        }
    };
    let cached_message_count = message_ids.len();
    let cache_action = if purge_local_data { "purge" } else { "detach" };

    if dry_run {
        return account_operation_result(
            true,
            format!(
                "Would remove account '{key}' from config and {cache_action} {cached_message_count} cached message(s)."
            ),
            Some(account_step(true, "Dry run only; no changes made.".into())),
            None,
            None,
            None,
        );
    }

    let save_result = {
        let _writing = state.config_write.lock().await;
        mxr_config::update_config(|config| {
            config.accounts.remove(key);
            refresh_default_account(config);
            Ok::<_, mxr_config::ConfigError>(())
        })
    }
    .map_err(|e| e.to_string());
    if let Err(error) = save_result {
        return account_operation_result(
            false,
            format!("Failed to remove account '{key}'."),
            Some(account_step(false, error)),
            None,
            None,
            None,
        );
    }

    if let Err(error) =
        super::draft_sync::drain_pending_provider_draft_deletions(state, Some(&account_id)).await
    {
        tracing::warn!(account = %account_id, %error, "best-effort provider draft deletion drain failed before account removal");
    }

    let local_result = if purge_local_data {
        match state
            .search
            .apply_batch(mxr_search::SearchUpdateBatch {
                entries: Vec::new(),
                removed_message_ids: message_ids.clone(),
            })
            .await
            .map_err(|e| e.to_string())
        {
            Ok(()) => match state.store.delete_account(&account_id).await {
                Ok(_) => {
                    crate::message_deletion::drain_pending_forgets(state).await;
                    Ok(())
                }
                Err(error) => Err(error.to_string()),
            },
            Err(error) => Err(error),
        }
    } else {
        state
            .store
            .set_account_enabled(&account_id, false)
            .await
            .map_err(|e| e.to_string())
    };
    if let Err(error) = local_result {
        return saved_but_not_applied(
            format!("Removed account '{key}' from config but failed to update cached mail."),
            account_step(false, error),
        );
    }

    state.clear_account_caches(&account_id);
    match state.reload_accounts_from_disk().await {
        Ok(()) => account_operation_result(
            true,
            if purge_local_data {
                format!(
                    "Removed account '{key}' and purged {cached_message_count} cached message(s)."
                )
            } else {
                format!("Removed account '{key}' from config; cached mail detached.")
            },
            Some(account_step(
                true,
                "Config saved and daemon runtime reloaded.".into(),
            )),
            None,
            None,
            None,
        ),
        Err(error) => saved_but_not_applied(
            format!("Removed account '{key}' but failed to reload runtime."),
            account_step(false, error),
        ),
    }
}

pub(super) async fn disable_account_config(
    state: &Arc<AppState>,
    key: &str,
) -> AccountOperationResult {
    let account_id = {
        let _writing = state.config_write.lock().await;
        match write_config_as_written(|config| {
            let account = config
                .accounts
                .get_mut(key)
                .ok_or_else(|| format!("Account '{key}' not found."))?;
            account.enabled = false;
            let account_id = config_account_id(key, account);
            refresh_default_account(config);
            Ok(account_id)
        }) {
            Ok(account_id) => account_id,
            Err(error) => {
                return account_operation_result(
                    false,
                    format!("Failed to disable account '{key}'."),
                    Some(account_step(false, error)),
                    None,
                    None,
                    None,
                )
            }
        }
    };
    if let Err(error) = state.store.set_account_enabled(&account_id, false).await {
        return saved_but_not_applied(
            format!("Disabled account '{key}' in config but failed to update cached mail."),
            account_step(false, error.to_string()),
        );
    }

    state.clear_account_caches(&account_id);
    match state.reload_accounts_from_disk().await {
        Ok(()) => account_operation_result(
            true,
            format!("Disabled account '{key}'."),
            Some(account_step(
                true,
                "Config saved and daemon runtime reloaded.".into(),
            )),
            None,
            None,
            None,
        ),
        Err(error) => saved_but_not_applied(
            format!("Disabled account '{key}' but failed to reload runtime."),
            account_step(false, error),
        ),
    }
}

pub fn repair_account_config(account: AccountConfigData) -> AccountOperationResult {
    match repair_account_passwords(&account) {
        Ok(count) => account_operation_result(
            true,
            format!("Repaired credentials for '{}'.", account.key),
            Some(account_step(
                true,
                format!("Stored {count} password-backed credential(s) on disk (secrets.toml, mode 0600)."),
            )),
            None,
            None,
            None,
        ),
        Err(error) => {
            let detail = error.to_string();
            let summary = if detail.contains("no password-backed") {
                format!(
                    "Account '{}' has no password-backed credentials to repair.",
                    account.key
                )
            } else {
                format!("Failed to repair credentials for '{}'.", account.key)
            };
            account_operation_result(
                false,
                summary,
                Some(account_step(false, detail)),
                None,
                None,
                None,
            )
        }
    }
}

fn refresh_default_account(config: &mut mxr_config::MxrConfig) {
    let current_default_is_enabled = config
        .general
        .default_account
        .as_ref()
        .and_then(|key| config.accounts.get(key))
        .is_some_and(|account| account.enabled);
    if current_default_is_enabled {
        return;
    }

    config.general.default_account = config
        .accounts
        .iter()
        .filter(|(_, account)| account.enabled)
        .map(|(key, _)| key.clone())
        .min();
}

pub(super) async fn authorize_account_config(
    account: AccountConfigData,
    reauthorize: bool,
) -> AccountOperationResult {
    let outlook_tenant = match &account.sync {
        Some(AccountSyncConfigData::OutlookPersonal { .. }) => {
            Some(mxr_provider_outlook::OutlookTenant::Personal)
        }
        Some(AccountSyncConfigData::OutlookWork { .. }) => {
            Some(mxr_provider_outlook::OutlookTenant::Work)
        }
        _ => match &account.send {
            Some(AccountSendConfigData::OutlookPersonal { .. }) => {
                Some(mxr_provider_outlook::OutlookTenant::Personal)
            }
            Some(AccountSendConfigData::OutlookWork { .. }) => {
                Some(mxr_provider_outlook::OutlookTenant::Work)
            }
            _ => None,
        },
    };
    if let Some(tenant) = outlook_tenant {
        let (client_id, token_ref) = match &account.sync {
            Some(
                AccountSyncConfigData::OutlookPersonal {
                    client_id,
                    token_ref,
                }
                | AccountSyncConfigData::OutlookWork {
                    client_id,
                    token_ref,
                },
            ) => (client_id.clone(), token_ref.clone()),
            _ => match &account.send {
                Some(
                    AccountSendConfigData::OutlookPersonal {
                        client_id,
                        token_ref,
                    }
                    | AccountSendConfigData::OutlookWork {
                        client_id,
                        token_ref,
                    },
                ) => (client_id.clone(), token_ref.clone()),
                _ => unreachable!(),
            },
        };
        let cid = client_id
            .or_else(|| mxr_provider_outlook::OutlookAuth::bundled_client_id().map(String::from))
            .unwrap_or_default();
        if cid.is_empty() {
            return account_operation_result(
                false,
                "Outlook authorization requires a client ID.".into(),
                None,
                Some(account_step(
                    false,
                    "No bundled client ID and none provided. Add client_id to account config."
                        .into(),
                )),
                None,
                None,
            );
        }
        let auth = crate::provider_credentials::outlook_auth(cid, token_ref, tenant);
        if !reauthorize {
            match auth.get_valid_access_token().await {
                Ok(_) => {
                    return account_operation_result(
                        true,
                        "Outlook authorization ready.".into(),
                        None,
                        Some(account_step(true, "Existing OAuth token valid.".into())),
                        None,
                        None,
                    );
                }
                Err(error @ mxr_provider_outlook::OutlookError::SignInLocked(_)) => {
                    return account_operation_result(
                        false,
                        "Outlook authorization failed.".into(),
                        None,
                        Some(account_step(false, error.to_string())),
                        None,
                        None,
                    );
                }
                Err(_) => {}
            }
        }
        let device_resp = match auth.start_device_flow().await {
            Ok(r) => r,
            Err(e) => {
                return account_operation_result(
                    false,
                    "Outlook authorization failed.".into(),
                    None,
                    Some(account_step(false, e.to_string())),
                    None,
                    None,
                );
            }
        };
        let device_code_url = device_resp
            .verification_uri_complete
            .clone()
            .unwrap_or_else(|| device_resp.verification_uri.clone());
        let device_code_user_code = device_resp.user_code.clone();
        let _ = open::that(&device_code_url);
        tracing::info!(
            user_code = %device_resp.user_code,
            url = %device_code_url,
            "Outlook device code flow started — user must enter code in browser"
        );
        return match auth
            .poll_for_token(&device_resp.device_code, device_resp.interval)
            .await
        {
            Ok(tokens) => {
                if let Err(e) = auth.save_tokens(&tokens).await {
                    account_operation_result(
                        false,
                        "Outlook authorization failed.".into(),
                        None,
                        Some(account_step(false, format!("Token save failed: {e}"))),
                        None,
                        None,
                    )
                } else {
                    AccountOperationResult {
                        ok: true,
                        saved: false,
                        summary: "Outlook authorization complete.".into(),
                        save: None,
                        auth: Some(account_step(true, "Token stored successfully.".into())),
                        sync: None,
                        send: None,
                        device_code_url: Some(device_code_url),
                        device_code_user_code: Some(device_code_user_code),
                        tls_cert_sha256: None,
                    }
                }
            }
            Err(e) => account_operation_result(
                false,
                "Outlook authorization failed.".into(),
                None,
                Some(account_step(false, e.to_string())),
                None,
                None,
            ),
        };
    }

    let Some(AccountSyncConfigData::Gmail {
        credential_source,
        client_id,
        client_secret,
        token_ref,
    }) = account.sync
    else {
        return account_operation_result(
            false,
            "Authorization is only available for Gmail and Outlook accounts.".into(),
            None,
            Some(account_step(
                false,
                "Selected account does not use Gmail or Outlook sync.".into(),
            )),
            None,
            None,
        );
    };

    let (client_id, client_secret) =
        match resolve_gmail_credentials(credential_source, client_id, client_secret) {
            Ok(creds) => creds,
            Err(error) => {
                return account_operation_result(
                    false,
                    "Gmail authorization unavailable.".into(),
                    None,
                    Some(account_step(false, error)),
                    None,
                    None,
                )
            }
        };

    let mut auth = crate::provider_credentials::gmail_auth(client_id, client_secret, token_ref);
    let auth_result = if reauthorize {
        auth.interactive_auth().await
    } else {
        match auth.load_usable().await {
            Ok(()) => Ok(()),
            Err(_) => auth.interactive_auth().await,
        }
    };

    match auth_result {
        Ok(()) => account_operation_result(
            true,
            if reauthorize {
                "Gmail authorization refreshed.".into()
            } else {
                "Gmail authorization ready.".into()
            },
            None,
            Some(account_step(
                true,
                if reauthorize {
                    "Browser authorization completed and token stored.".into()
                } else {
                    "OAuth token is available for this Gmail account.".into()
                },
            )),
            None,
            None,
        ),
        Err(error) => account_operation_result(
            false,
            "Gmail authorization failed.".into(),
            None,
            Some(account_step(
                false,
                friendly_gmail_auth_error(&error.to_string()),
            )),
            None,
            None,
        ),
    }
}

pub(super) async fn test_account_config(account: AccountConfigData) -> AccountOperationResult {
    if let Err(error) = persist_account_passwords(&account) {
        return account_operation_result(
            false,
            "Failed to persist account secrets before testing.".into(),
            None,
            Some(account_step(false, error.to_string())),
            None,
            None,
        );
    }

    let mut auth = None;
    let mut sync = None;
    let mut send = None;
    let mut ok = true;
    let mut tls_fingerprint = None;

    if let Some(sync_config) = account.sync.clone() {
        match sync_config {
            AccountSyncConfigData::Gmail {
                credential_source,
                client_id,
                client_secret,
                token_ref,
            } => {
                let creds = resolve_gmail_credentials(credential_source, client_id, client_secret);
                match creds {
                    Ok((client_id, client_secret)) => {
                        let mut gmail_auth = crate::provider_credentials::gmail_auth(
                            client_id,
                            client_secret,
                            token_ref,
                        );
                        let auth_result = match gmail_auth.load_usable().await {
                            Ok(()) => Ok("Existing OAuth token loaded.".to_string()),
                            Err(_) => gmail_auth.interactive_auth().await.map(|_| {
                                "Browser authorization completed and token stored.".to_string()
                            }),
                        };
                        match auth_result {
                            Ok(detail) => {
                                auth = Some(account_step(true, detail));
                                let client =
                                    mxr_provider_gmail::client::GmailClient::new(gmail_auth);
                                match client.list_labels().await {
                                    Ok(response) => {
                                        let count =
                                            response.labels.map_or(0, |labels| labels.len());
                                        sync = Some(account_step(
                                            true,
                                            format!("Gmail sync ok: {count} labels"),
                                        ));
                                    }
                                    Err(error) => {
                                        ok = false;
                                        sync = Some(account_step(false, error.to_string()));
                                    }
                                }
                            }
                            Err(error) => {
                                ok = false;
                                auth = Some(account_step(
                                    false,
                                    friendly_gmail_auth_error(&error.to_string()),
                                ));
                                sync = Some(account_step(
                                    false,
                                    "Skipped Gmail sync because authorization failed.".into(),
                                ));
                            }
                        }
                    }
                    Err(error) => {
                        ok = false;
                        auth = Some(account_step(false, error));
                        sync = Some(account_step(
                            false,
                            "Skipped Gmail sync because OAuth credentials are unavailable.".into(),
                        ));
                    }
                }
            }
            AccountSyncConfigData::Imap {
                host,
                port,
                username,
                password_ref,
                auth_required,
                use_tls,
                tls_mode,
                max_connections,
                tls_cert_sha256,
                ..
            } => {
                match crate::provider_credentials::imap_config_with_credentials(
                    host,
                    port,
                    username,
                    password_ref,
                    auth_required,
                    use_tls,
                    tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_imap),
                    max_connections,
                )
                .and_then(|config| Ok(config.with_tls_cert_sha256(tls_cert_sha256)?))
                {
                    Ok(config) => {
                        let provider = mxr_provider_imap::ImapProvider::new(
                            mxr_core::AccountId::from_provider_id("imap", &account.email),
                            config,
                        );
                        match provider.server_certificate_sha256().await {
                            Ok(fingerprint) => tls_fingerprint = fingerprint,
                            Err(error) => {
                                tracing::debug!("IMAP certificate probe failed: {error}");
                            }
                        }
                        match provider.sync_labels().await {
                            Ok(folders) => {
                                sync = Some(account_step(
                                    true,
                                    format!("IMAP sync ok: {} folders", folders.len()),
                                ));
                            }
                            Err(error) => {
                                ok = false;
                                sync = Some(account_step(false, error.to_string()));
                            }
                        }
                    }
                    Err(error) => {
                        ok = false;
                        sync = Some(account_step(false, error.to_string()));
                    }
                }
            }
            AccountSyncConfigData::OutlookPersonal {
                client_id,
                token_ref,
            }
            | AccountSyncConfigData::OutlookWork {
                client_id,
                token_ref,
            } => {
                let tenant = match &account.sync {
                    Some(AccountSyncConfigData::OutlookWork { .. }) => {
                        mxr_provider_outlook::OutlookTenant::Work
                    }
                    _ => mxr_provider_outlook::OutlookTenant::Personal,
                };
                let cid =
                    client_id.or_else(|| mxr_provider_outlook::BUNDLED_CLIENT_ID.map(String::from));
                match cid {
                    None => {
                        ok = false;
                        sync = Some(account_step(
                            false,
                            "No client_id and no bundled OUTLOOK_CLIENT_ID".into(),
                        ));
                    }
                    Some(cid) => {
                        let auth_inst = std::sync::Arc::new(
                            crate::provider_credentials::outlook_auth(cid, token_ref, tenant),
                        );
                        let email = account.email.clone();
                        let token_fn: std::sync::Arc<
                            dyn Fn() -> futures::future::BoxFuture<'static, anyhow::Result<String>>
                                + Send
                                + Sync,
                        > = std::sync::Arc::new(move || {
                            let a = auth_inst.clone();
                            Box::pin(async move {
                                a.get_valid_access_token()
                                    .await
                                    .map_err(|e| anyhow::anyhow!(e))
                            })
                        });
                        let factory = mxr_provider_imap::XOAuth2ImapSessionFactory::new(
                            "outlook.office365.com".to_string(),
                            993,
                            email.clone(),
                            token_fn,
                        );
                        let provider = mxr_provider_imap::ImapProvider::with_session_factory(
                            mxr_core::AccountId::from_provider_id("outlook", &email),
                            mxr_provider_imap::config::ImapConfig::new(
                                "outlook.office365.com".to_string(),
                                993,
                                email,
                                String::new(),
                                true,
                                true,
                            ),
                            Box::new(factory),
                        );
                        match provider.sync_labels().await {
                            Ok(folders) => {
                                sync = Some(account_step(
                                    true,
                                    format!("Outlook IMAP ok: {} folders", folders.len()),
                                ));
                            }
                            Err(error) => {
                                ok = false;
                                sync = Some(account_step(false, error.to_string()));
                            }
                        }
                    }
                }
            }
            AccountSyncConfigData::Jmap {
                session_url,
                username,
                password_ref,
                bearer_token_ref,
                auth_required,
                ..
            } => {
                match crate::provider_credentials::jmap_config_with_credentials(
                    session_url,
                    username,
                    password_ref,
                    bearer_token_ref,
                    auth_required,
                )
                .and_then(|config| {
                    mxr_provider_jmap::JmapProvider::new(
                        mxr_core::AccountId::from_provider_id("jmap", &account.email),
                        config,
                    )
                    .map_err(|error| error.to_string())
                }) {
                    Ok(provider) => match provider.test_connection().await {
                        Ok(session) => {
                            sync = Some(account_step(
                                true,
                                format!("JMAP sync ok: account {}", session.mail_account_id),
                            ));
                        }
                        Err(error) => {
                            ok = false;
                            sync = Some(account_step(false, error.to_string()));
                        }
                    },
                    Err(error) => {
                        ok = false;
                        sync = Some(account_step(false, error));
                    }
                }
            }
            AccountSyncConfigData::Pop3 {
                host,
                port,
                username,
                password_ref,
                auth_required,
                use_tls,
                tls_mode,
                tls_cert_sha256,
                leave_on_server,
                ..
            } => {
                match crate::provider_credentials::pop3_config_with_credentials(
                    host,
                    port,
                    username,
                    password_ref,
                    auth_required,
                    use_tls,
                    tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_pop3),
                    tls_cert_sha256,
                    leave_on_server,
                ) {
                    Ok(config) => {
                        let provider = mxr_provider_pop3::Pop3Provider::new(
                            mxr_core::AccountId::from_provider_id("pop3", &account.email),
                            config,
                        );
                        match provider.server_certificate_sha256().await {
                            Ok(fingerprint) => tls_fingerprint = fingerprint,
                            Err(error) => {
                                tracing::debug!("POP3 certificate probe failed: {error}");
                            }
                        }
                        match provider.test_connection().await {
                            Ok(()) => {
                                sync = Some(account_step(true, "POP3 sync ok".into()));
                            }
                            Err(error) => {
                                ok = false;
                                sync = Some(account_step(false, error.to_string()));
                            }
                        }
                    }
                    Err(error) => {
                        ok = false;
                        sync = Some(account_step(false, error));
                    }
                }
            }
            AccountSyncConfigData::Fake => {
                sync = Some(account_step(true, "Fake sync provider (test-only)".into()));
            }
        }
    }

    match account.send {
        Some(AccountSendConfigData::Gmail) => {
            let gmail_sync_auth_ok = matches!(
                (&account.sync, auth.as_ref()),
                (Some(AccountSyncConfigData::Gmail { .. }), Some(step)) if step.ok
            );
            let has_gmail_sync = matches!(account.sync, Some(AccountSyncConfigData::Gmail { .. }));
            if gmail_sync_auth_ok {
                send = Some(account_step(
                    true,
                    "Gmail send reachable (shares OAuth credentials with sync).".into(),
                ));
            } else if has_gmail_sync {
                ok = false;
                send = Some(account_step(
                    false,
                    "Gmail send unavailable because Gmail authorization failed.".into(),
                ));
            } else {
                ok = false;
                send = Some(account_step(
                    false,
                    "Gmail send requires a Gmail sync configuration to provide OAuth credentials."
                        .into(),
                ));
            }
        }
        Some(AccountSendConfigData::Jmap) => {
            let jmap_sync_ok = matches!(
                (&account.sync, sync.as_ref()),
                (Some(AccountSyncConfigData::Jmap { .. }), Some(step)) if step.ok
            );
            let has_jmap_sync = matches!(account.sync, Some(AccountSyncConfigData::Jmap { .. }));
            if jmap_sync_ok {
                send = Some(account_step(
                    true,
                    "JMAP send reachable (shares session and credentials with sync).".into(),
                ));
            } else if has_jmap_sync {
                ok = false;
                send = Some(account_step(
                    false,
                    "JMAP send unavailable because JMAP sync check failed.".into(),
                ));
            } else {
                ok = false;
                send = Some(account_step(
                    false,
                    "JMAP send requires a JMAP sync configuration to provide session credentials."
                        .into(),
                ));
            }
        }
        Some(
            send_cfg @ (AccountSendConfigData::OutlookPersonal { .. }
            | AccountSendConfigData::OutlookWork { .. }),
        ) => {
            let (token_ref, send_client_id, tenant) = match send_cfg {
                AccountSendConfigData::OutlookPersonal {
                    token_ref,
                    client_id,
                } => (
                    token_ref,
                    client_id,
                    mxr_provider_outlook::OutlookTenant::Personal,
                ),
                AccountSendConfigData::OutlookWork {
                    token_ref,
                    client_id,
                } => (
                    token_ref,
                    client_id,
                    mxr_provider_outlook::OutlookTenant::Work,
                ),
                _ => unreachable!(),
            };
            let cid = send_client_id
                .or_else(|| match &account.sync {
                    Some(
                        AccountSyncConfigData::OutlookPersonal {
                            client_id: Some(id),
                            ..
                        }
                        | AccountSyncConfigData::OutlookWork {
                            client_id: Some(id),
                            ..
                        },
                    ) => Some(id.clone()),
                    _ => None,
                })
                .or_else(|| mxr_provider_outlook::BUNDLED_CLIENT_ID.map(String::from));
            match cid {
                None => {
                    ok = false;
                    send = Some(account_step(
                        false,
                        "No client_id and no bundled OUTLOOK_CLIENT_ID for Outlook send".into(),
                    ));
                }
                Some(cid) => {
                    let auth_inst = std::sync::Arc::new(crate::provider_credentials::outlook_auth(
                        cid, token_ref, tenant,
                    ));
                    let email = account.email.clone();
                    let token_fn: std::sync::Arc<
                        dyn Fn() -> futures::future::BoxFuture<'static, anyhow::Result<String>>
                            + Send
                            + Sync,
                    > = std::sync::Arc::new(move || {
                        let a = auth_inst.clone();
                        Box::pin(async move {
                            a.get_valid_access_token()
                                .await
                                .map_err(|e| anyhow::anyhow!(e))
                        })
                    });
                    let smtp_host = match tenant {
                        mxr_provider_outlook::OutlookTenant::Personal => "smtp-mail.outlook.com",
                        mxr_provider_outlook::OutlookTenant::Work => "smtp.office365.com",
                    };
                    let provider = mxr_provider_outlook::OutlookSmtpSendProvider::new(
                        smtp_host.to_string(),
                        587,
                        email,
                        token_fn,
                    );
                    match provider.test_connection().await {
                        Ok(()) => {
                            send = Some(account_step(true, "Outlook SMTP ok".into()));
                        }
                        Err(error) => {
                            ok = false;
                            send = Some(account_step(false, error));
                        }
                    }
                }
            }
        }
        Some(AccountSendConfigData::Fake) => {
            send = Some(account_step(true, "Fake send provider (test-only)".into()));
        }
        Some(AccountSendConfigData::Smtp {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            ..
        }) => {
            let config = match crate::provider_credentials::smtp_config_with_credentials(
                host,
                port,
                username,
                password_ref,
                auth_required,
                use_tls,
                tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_smtp),
                tls_cert_sha256,
            ) {
                Ok(config) => config,
                Err(error) => {
                    ok = false;
                    send = Some(account_step(false, error.to_string()));
                    return account_operation_result(
                        ok,
                        format!("Account '{}' test failed.", account.key),
                        None,
                        auth,
                        sync,
                        send,
                    );
                }
            };
            let provider = mxr_provider_smtp::SmtpSendProvider::new(config);
            match provider.test_connection().await {
                Ok(()) => {
                    send = Some(account_step(true, "SMTP send ok".into()));
                }
                Err(error) => {
                    ok = false;
                    send = Some(account_step(false, error.to_string()));
                }
            }
        }
        None if account.sync.is_none() => {
            ok = false;
            send = Some(account_step(
                false,
                "No sync or send configuration provided.".into(),
            ));
        }
        None => {}
    }

    let mut result = account_operation_result(
        ok,
        if ok {
            format!("Account '{}' test passed.", account.key)
        } else {
            format!("Account '{}' test failed.", account.key)
        },
        None,
        auth,
        sync,
        send,
    );
    result.tls_cert_sha256 = tls_fingerprint;
    result
}

pub(super) fn account_step(ok: bool, detail: String) -> AccountOperationStep {
    AccountOperationStep { ok, detail }
}

pub(super) fn saved_but_not_applied(
    summary: String,
    step: AccountOperationStep,
) -> AccountOperationResult {
    let mut result = account_operation_result(false, summary, Some(step), None, None, None);
    result.saved = true;
    result
}

pub(super) fn account_operation_result(
    ok: bool,
    summary: String,
    save: Option<AccountOperationStep>,
    auth: Option<AccountOperationStep>,
    sync: Option<AccountOperationStep>,
    send: Option<AccountOperationStep>,
) -> AccountOperationResult {
    AccountOperationResult {
        ok,
        saved: false,
        summary,
        save,
        auth,
        sync,
        send,
        device_code_url: None,
        device_code_user_code: None,
        tls_cert_sha256: None,
    }
}

pub(super) fn resolve_gmail_credentials(
    credential_source: GmailCredentialSourceData,
    client_id: String,
    client_secret: Option<String>,
) -> Result<(String, String), String> {
    match credential_source {
        GmailCredentialSourceData::Bundled => {
            match (
                mxr_provider_gmail::auth::BUNDLED_CLIENT_ID,
                mxr_provider_gmail::auth::BUNDLED_CLIENT_SECRET,
            ) {
                (Some(id), Some(secret)) => Ok((id.to_string(), secret.to_string())),
                _ => {
                    if client_id.trim().is_empty()
                        || client_secret.as_deref().unwrap_or("").trim().is_empty()
                    {
                        Err("This mxr build does not include one-click Gmail OAuth credentials. Install an official release build, run `mxr demo`, or switch Gmail Credential source to Custom and enter your own Google OAuth client ID/client secret.".into())
                    } else {
                        Ok((client_id, client_secret.unwrap_or_default()))
                    }
                }
            }
        }
        GmailCredentialSourceData::Custom => {
            if client_id.trim().is_empty()
                || client_secret.as_deref().unwrap_or("").trim().is_empty()
            {
                Err("Custom Gmail OAuth requires both client ID and client secret.".into())
            } else {
                Ok((client_id, client_secret.unwrap_or_default()))
            }
        }
    }
}

pub(super) fn friendly_gmail_auth_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("invalid_client") {
        return format!(
            "{raw}\n\nGoogle rejected the OAuth client. Most likely the client in Google Cloud Console is not type \"Desktop app\". mxr uses the installed-application flow with an http://localhost redirect, which only works with Desktop app credentials.\n\nFix:\n  1. Open https://console.cloud.google.com/apis/credentials\n  2. Find the OAuth 2.0 Client ID being used (check the client_id reported in this build).\n  3. If its Application type is not \"Desktop app\", create a new one of type \"Desktop app\".\n  4. Re-run Gmail onboarding with the new credentials, or rebuild mxr with updated GMAIL_CLIENT_ID/GMAIL_CLIENT_SECRET.\n\nSee https://mxr.sh/getting-started/gmail-setup/ for full instructions."
        );
    }
    if lower.contains("access_denied") {
        return format!(
            "{raw}\n\nYou (or Google) denied the consent screen. If the OAuth app is in \"Testing\" mode, make sure your Google account is added under \"Test users\" in the OAuth consent screen settings."
        );
    }
    if lower.contains("invalid_scope") {
        return format!(
            "{raw}\n\nGoogle rejected the requested scopes. Make sure the Gmail API is enabled for the project in https://console.cloud.google.com/apis/library/gmail.googleapis.com and the OAuth consent screen lists the gmail.modify scope."
        );
    }
    raw.to_string()
}

fn sync_config_to_data(sync: mxr_config::SyncProviderConfig) -> AccountSyncConfigData {
    match sync {
        mxr_config::SyncProviderConfig::Gmail {
            credential_source,
            client_id,
            client_secret,
            token_ref,
        } => AccountSyncConfigData::Gmail {
            credential_source: match credential_source {
                mxr_config::GmailCredentialSource::Bundled => GmailCredentialSourceData::Bundled,
                mxr_config::GmailCredentialSource::Custom => GmailCredentialSourceData::Custom,
            },
            client_id,
            client_secret,
            token_ref,
        },
        mxr_config::SyncProviderConfig::Imap {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            max_connections,
            tls_cert_sha256,
            ..
        } => AccountSyncConfigData::Imap {
            host,
            port,
            username,
            password_ref,
            password: None,
            auth_required,
            use_tls,
            tls_mode: tls_mode.map(crate::provider_credentials::config_tls_mode_to_protocol),
            max_connections,
            tls_cert_sha256,
        },
        mxr_config::SyncProviderConfig::OutlookPersonal {
            client_id,
            token_ref,
        } => AccountSyncConfigData::OutlookPersonal {
            client_id,
            token_ref,
        },
        mxr_config::SyncProviderConfig::OutlookWork {
            client_id,
            token_ref,
        } => AccountSyncConfigData::OutlookWork {
            client_id,
            token_ref,
        },
        mxr_config::SyncProviderConfig::Jmap {
            session_url,
            username,
            password_ref,
            bearer_token_ref,
            auth_required,
        } => AccountSyncConfigData::Jmap {
            session_url,
            username,
            password_ref,
            password: None,
            bearer_token_ref,
            bearer_token: None,
            auth_required,
        },
        mxr_config::SyncProviderConfig::Pop3 {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            leave_on_server,
        } => AccountSyncConfigData::Pop3 {
            host,
            port,
            username,
            password_ref,
            password: None,
            auth_required,
            use_tls,
            tls_mode: tls_mode.map(crate::provider_credentials::config_tls_mode_to_protocol),
            tls_cert_sha256,
            leave_on_server,
        },
        mxr_config::SyncProviderConfig::Fake => AccountSyncConfigData::Fake,
    }
}

pub(crate) fn config_account_id(
    _key: &str,
    account: &mxr_config::AccountConfig,
) -> mxr_core::AccountId {
    let kind = account
        .sync
        .as_ref()
        .map(config_sync_kind_label)
        .or_else(|| account.send.as_ref().map(config_send_kind_label))
        .unwrap_or_else(|| "account".to_string());
    mxr_core::AccountId::from_provider_id(&kind, &account.email)
}

fn config_sync_kind_label(sync: &mxr_config::SyncProviderConfig) -> String {
    match sync {
        mxr_config::SyncProviderConfig::Gmail { .. } => "gmail".into(),
        mxr_config::SyncProviderConfig::Imap { .. } => "imap".into(),
        mxr_config::SyncProviderConfig::OutlookPersonal { .. } => "outlook".into(),
        mxr_config::SyncProviderConfig::OutlookWork { .. } => "outlook-work".into(),
        mxr_config::SyncProviderConfig::Jmap { .. } => "jmap".into(),
        mxr_config::SyncProviderConfig::Pop3 { .. } => "pop3".into(),
        mxr_config::SyncProviderConfig::Fake => "fake".into(),
    }
}

fn config_send_kind_label(send: &mxr_config::SendProviderConfig) -> String {
    match send {
        mxr_config::SendProviderConfig::Gmail => "gmail".into(),
        mxr_config::SendProviderConfig::Jmap => "jmap".into(),
        mxr_config::SendProviderConfig::Smtp { .. } => "smtp".into(),
        mxr_config::SendProviderConfig::OutlookPersonal { .. } => "outlook".into(),
        mxr_config::SendProviderConfig::OutlookWork { .. } => "outlook-work".into(),
        mxr_config::SendProviderConfig::Fake => "fake".into(),
    }
}

fn account_primary_provider_kind(account: &mxr_config::AccountConfig) -> String {
    account
        .sync
        .as_ref()
        .map(config_sync_kind_label)
        .or_else(|| account.send.as_ref().map(config_send_kind_label))
        .unwrap_or_else(|| "unknown".into())
}

fn config_account_capabilities(account: &mxr_config::AccountConfig) -> AccountCapabilitiesData {
    let mut capabilities = account
        .sync
        .as_ref()
        .map(config_sync_capabilities)
        .unwrap_or_default();
    capabilities.supports_send = account.send.is_some();
    capabilities.supports_server_drafts = false;
    capabilities
}

fn config_sync_capabilities(sync: &mxr_config::SyncProviderConfig) -> AccountCapabilitiesData {
    match sync {
        mxr_config::SyncProviderConfig::Gmail { .. } => AccountCapabilitiesData {
            labels: true,
            server_search: true,
            delta_sync: true,
            batch_operations: true,
            native_thread_ids: true,
            ..AccountCapabilitiesData::default()
        },
        mxr_config::SyncProviderConfig::Imap { .. } => AccountCapabilitiesData {
            server_search: true,
            delta_sync: true,
            push: true,
            ..AccountCapabilitiesData::default()
        },
        mxr_config::SyncProviderConfig::Jmap { .. } => AccountCapabilitiesData {
            labels: true,
            server_search: true,
            delta_sync: true,
            batch_operations: true,
            native_thread_ids: true,
            ..AccountCapabilitiesData::default()
        },
        mxr_config::SyncProviderConfig::Pop3 { .. } => AccountCapabilitiesData {
            delta_sync: true,
            ..AccountCapabilitiesData::default()
        },
        mxr_config::SyncProviderConfig::Fake => AccountCapabilitiesData {
            labels: true,
            native_thread_ids: true,
            ..AccountCapabilitiesData::default()
        },
        mxr_config::SyncProviderConfig::OutlookPersonal { .. }
        | mxr_config::SyncProviderConfig::OutlookWork { .. } => AccountCapabilitiesData::default(),
    }
}

fn provider_kind_label(kind: &mxr_core::ProviderKind) -> &'static str {
    match kind {
        mxr_core::ProviderKind::Gmail => "gmail",
        mxr_core::ProviderKind::Imap => "imap",
        mxr_core::ProviderKind::Jmap => "jmap",
        mxr_core::ProviderKind::Pop3 => "pop3",
        mxr_core::ProviderKind::Smtp => "smtp",
        mxr_core::ProviderKind::OutlookPersonal => "outlook-personal",
        mxr_core::ProviderKind::OutlookWork => "outlook-work",
        mxr_core::ProviderKind::Fake => "fake",
    }
}

fn send_config_to_data(send: mxr_config::SendProviderConfig) -> AccountSendConfigData {
    match send {
        mxr_config::SendProviderConfig::Gmail => AccountSendConfigData::Gmail,
        mxr_config::SendProviderConfig::Jmap => AccountSendConfigData::Jmap,
        mxr_config::SendProviderConfig::OutlookPersonal {
            client_id,
            token_ref,
        } => AccountSendConfigData::OutlookPersonal {
            client_id,
            token_ref,
        },
        mxr_config::SendProviderConfig::OutlookWork {
            client_id,
            token_ref,
        } => AccountSendConfigData::OutlookWork {
            client_id,
            token_ref,
        },
        mxr_config::SendProviderConfig::Smtp {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            tls_cert_sha256,
        } => AccountSendConfigData::Smtp {
            host,
            port,
            username,
            password_ref,
            password: None,
            auth_required,
            use_tls,
            tls_mode: tls_mode.map(crate::provider_credentials::config_tls_mode_to_protocol),
            tls_cert_sha256,
        },
        mxr_config::SendProviderConfig::Fake => AccountSendConfigData::Fake,
    }
}

fn sync_data_to_config(
    data: AccountSyncConfigData,
    existing: Option<&mxr_config::SyncProviderConfig>,
) -> Result<mxr_config::SyncProviderConfig, String> {
    match data {
        AccountSyncConfigData::Gmail {
            credential_source,
            client_id,
            client_secret,
            token_ref,
        } => Ok(mxr_config::SyncProviderConfig::Gmail {
            credential_source: match credential_source {
                GmailCredentialSourceData::Bundled => mxr_config::GmailCredentialSource::Bundled,
                GmailCredentialSourceData::Custom => mxr_config::GmailCredentialSource::Custom,
            },
            client_id,
            client_secret,
            token_ref,
        }),
        AccountSyncConfigData::Imap {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            max_connections,
            tls_cert_sha256,
            ..
        } => {
            let (archive_folder, trash_folder) = match existing {
                Some(mxr_config::SyncProviderConfig::Imap {
                    archive_folder,
                    trash_folder,
                    ..
                }) => (archive_folder.clone(), trash_folder.clone()),
                _ => (None, None),
            };
            Ok(mxr_config::SyncProviderConfig::Imap {
                host,
                port,
                username,
                password_ref,
                auth_required,
                use_tls,
                tls_mode: tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_config),
                max_connections,
                tls_cert_sha256,
                archive_folder,
                trash_folder,
            })
        }
        AccountSyncConfigData::OutlookPersonal {
            client_id,
            token_ref,
        } => Ok(mxr_config::SyncProviderConfig::OutlookPersonal {
            client_id,
            token_ref,
        }),
        AccountSyncConfigData::OutlookWork {
            client_id,
            token_ref,
        } => Ok(mxr_config::SyncProviderConfig::OutlookWork {
            client_id,
            token_ref,
        }),
        AccountSyncConfigData::Jmap {
            session_url,
            username,
            password_ref,
            bearer_token_ref,
            auth_required,
            ..
        } => Ok(mxr_config::SyncProviderConfig::Jmap {
            session_url,
            username,
            password_ref,
            bearer_token_ref,
            auth_required,
        }),
        AccountSyncConfigData::Pop3 {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            leave_on_server,
            ..
        } => Ok(mxr_config::SyncProviderConfig::Pop3 {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode: tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_config),
            tls_cert_sha256,
            leave_on_server,
        }),
        AccountSyncConfigData::Fake => Ok(mxr_config::SyncProviderConfig::Fake),
    }
}

fn send_data_to_config(
    data: AccountSendConfigData,
) -> Result<mxr_config::SendProviderConfig, String> {
    match data {
        AccountSendConfigData::Gmail => Ok(mxr_config::SendProviderConfig::Gmail),
        AccountSendConfigData::Jmap => Ok(mxr_config::SendProviderConfig::Jmap),
        AccountSendConfigData::OutlookPersonal {
            client_id,
            token_ref,
        } => Ok(mxr_config::SendProviderConfig::OutlookPersonal {
            client_id,
            token_ref,
        }),
        AccountSendConfigData::OutlookWork {
            client_id,
            token_ref,
        } => Ok(mxr_config::SendProviderConfig::OutlookWork {
            client_id,
            token_ref,
        }),
        AccountSendConfigData::Fake => Ok(mxr_config::SendProviderConfig::Fake),
        AccountSendConfigData::Smtp {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            ..
        } => Ok(mxr_config::SendProviderConfig::Smtp {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode: tls_mode.map(crate::provider_credentials::protocol_tls_mode_to_config),
            tls_cert_sha256,
        }),
    }
}

fn persist_account_passwords(account: &AccountConfigData) -> anyhow::Result<()> {
    tracing::debug!(
        account_key = %account.key,
        sync_kind = %match account.sync {
            Some(AccountSyncConfigData::Gmail { .. }) => "gmail",
            Some(AccountSyncConfigData::Imap { .. }) => "imap",
            Some(AccountSyncConfigData::OutlookPersonal { .. }) => "outlook",
            Some(AccountSyncConfigData::OutlookWork { .. }) => "outlook-work",
            Some(AccountSyncConfigData::Jmap { .. }) => "jmap",
            Some(AccountSyncConfigData::Pop3 { .. }) => "pop3",
            Some(AccountSyncConfigData::Fake) => "fake",
            None => "none",
        },
        send_kind = %match account.send {
            Some(AccountSendConfigData::Gmail) => "gmail",
            Some(AccountSendConfigData::Jmap) => "jmap",
            Some(AccountSendConfigData::Smtp { .. }) => "smtp",
            Some(AccountSendConfigData::OutlookPersonal { .. }) => "outlook",
            Some(AccountSendConfigData::OutlookWork { .. }) => "outlook-work",
            Some(AccountSendConfigData::Fake) => "fake",
            None => "none",
        },
        has_inline_imap_password = matches!(
            account.sync,
            Some(AccountSyncConfigData::Imap {
                password: Some(ref password),
                ..
            }) if !password.is_empty()
        ),
        has_inline_smtp_password = matches!(
            account.send,
            Some(AccountSendConfigData::Smtp {
                password: Some(ref password),
                ..
            }) if !password.is_empty()
        ),
        "persisting inline account credentials if supplied"
    );

    if let Some(AccountSyncConfigData::Imap {
        auth_required,
        username,
        password_ref,
        password: Some(password),
        ..
    }) = &account.sync
    {
        persist_account_password("IMAP", *auth_required, username, password_ref, password)?;
    }

    if let Some(AccountSyncConfigData::Jmap {
        session_url,
        auth_required,
        username,
        password_ref,
        password,
        bearer_token_ref,
        bearer_token,
    }) = &account.sync
    {
        let secret_account = if username.trim().is_empty() {
            session_url.as_str()
        } else {
            username.as_str()
        };
        if let Some(password) = password {
            persist_account_password(
                "JMAP",
                *auth_required,
                secret_account,
                password_ref,
                password,
            )?;
        }
        if let Some(token) = bearer_token {
            let token_ref = bearer_token_ref.as_deref().unwrap_or_default();
            persist_account_password(
                "JMAP bearer token",
                *auth_required,
                secret_account,
                token_ref,
                token,
            )?;
        }
    }

    if let Some(AccountSyncConfigData::Pop3 {
        auth_required,
        username,
        password_ref,
        password: Some(password),
        ..
    }) = &account.sync
    {
        persist_account_password("POP3", *auth_required, username, password_ref, password)?;
    }

    if let Some(AccountSendConfigData::Smtp {
        auth_required,
        username,
        password_ref,
        password: Some(password),
        ..
    }) = &account.send
    {
        persist_account_password("SMTP", *auth_required, username, password_ref, password)?;
    }

    Ok(())
}

fn repair_account_passwords(account: &AccountConfigData) -> anyhow::Result<usize> {
    let mut repaired = 0usize;
    let mut repairable = 0usize;

    if let Some(AccountSyncConfigData::Imap {
        auth_required,
        username,
        password_ref,
        password,
        ..
    }) = &account.sync
    {
        if *auth_required {
            repairable += 1;
            let password = password
                .as_deref()
                .filter(|password| !password.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!("IMAP password is required to repair this account.")
                })?;
            persist_account_password("IMAP", true, username, password_ref, password)?;
            repaired += 1;
        }
    }

    if let Some(AccountSyncConfigData::Jmap {
        session_url,
        auth_required,
        username,
        password_ref,
        password,
        bearer_token_ref,
        bearer_token,
    }) = &account.sync
    {
        if *auth_required {
            let secret_account = if username.trim().is_empty() {
                session_url.as_str()
            } else {
                username.as_str()
            };
            let has_token_ref = bearer_token_ref
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty());
            let has_password_ref = !password_ref.trim().is_empty();
            if has_token_ref {
                repairable += 1;
                let token = bearer_token
                    .as_deref()
                    .filter(|token| !token.is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("JMAP bearer token is required to repair this account.")
                    })?;
                let token_ref = bearer_token_ref.as_deref().unwrap_or_default();
                persist_account_password(
                    "JMAP bearer token",
                    true,
                    secret_account,
                    token_ref,
                    token,
                )?;
                repaired += 1;
            }
            if has_password_ref {
                repairable += 1;
                let password = password
                    .as_deref()
                    .filter(|password| !password.is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("JMAP password is required to repair this account.")
                    })?;
                persist_account_password("JMAP", true, secret_account, password_ref, password)?;
                repaired += 1;
            }
        }
    }

    if let Some(AccountSyncConfigData::Pop3 {
        auth_required,
        username,
        password_ref,
        password,
        ..
    }) = &account.sync
    {
        if *auth_required {
            repairable += 1;
            let password = password
                .as_deref()
                .filter(|password| !password.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!("POP3 password is required to repair this account.")
                })?;
            persist_account_password("POP3", true, username, password_ref, password)?;
            repaired += 1;
        }
    }

    if let Some(AccountSendConfigData::Smtp {
        auth_required,
        username,
        password_ref,
        password,
        ..
    }) = &account.send
    {
        if *auth_required {
            repairable += 1;
            let password = password
                .as_deref()
                .filter(|password| !password.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!("SMTP password is required to repair this account.")
                })?;
            persist_account_password("SMTP", true, username, password_ref, password)?;
            repaired += 1;
        }
    }

    if repairable == 0 {
        anyhow::bail!(
            "Account '{}' has no password-backed IMAP/SMTP/JMAP/POP3 credentials to repair",
            account.key
        );
    }

    Ok(repaired)
}

fn persist_account_password(
    service: &str,
    auth_required: bool,
    username: &str,
    password_ref: &str,
    password: &str,
) -> anyhow::Result<()> {
    if !auth_required || password.is_empty() {
        tracing::debug!(
            credential_service = service,
            password_ref,
            auth_required,
            password_supplied = !password.is_empty(),
            "skipping credential persist"
        );
        return Ok(());
    }
    if username.trim().is_empty() {
        anyhow::bail!("{service} user is required to store the password.");
    }
    if password_ref.trim().is_empty() {
        anyhow::bail!("{service} pass ref is required to store the password.");
    }
    tracing::info!(
        credential_service = service,
        password_ref,
        "persisting credential to disk"
    );
    let scoped_ref = crate::provider_credentials::scoped_password_ref(password_ref);
    let skip_keychain = crate::provider_credentials::keychain_disabled();
    persist_credential(
        service,
        &mxr_config::SecretStore::at_default_path(),
        &scoped_ref,
        username,
        password,
        |service, account, secret| {
            if skip_keychain {
                Ok(())
            } else {
                mxr_keychain::set_password(service, account, secret)
            }
        },
    )?;

    tracing::info!(
        credential_service = service,
        password_ref,
        "credential persisted to disk"
    );
    Ok(())
}

fn persist_credential<F, E>(
    service: &str,
    store: &mxr_config::SecretStore,
    scoped_ref: &str,
    username: &str,
    password: &str,
    keychain_set: F,
) -> anyhow::Result<()>
where
    F: FnOnce(&str, &str, &str) -> Result<(), E>,
    E: std::fmt::Display,
{
    store.set(scoped_ref, username, password).map_err(|error| {
        anyhow::anyhow!("failed to persist {service} credential to disk: {error}")
    })?;

    if let Err(error) = keychain_set(scoped_ref, username, password) {
        tracing::warn!(
            credential_service = service,
            error = %error,
            "keychain mirror write failed (non-fatal); credential is stored on disk"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keychain_write_failure_does_not_fail_persist_and_disk_wins() {
        #![expect(
            clippy::unwrap_used,
            reason = "test unwraps fixture setup for direct failures"
        )]
        let dir = tempfile::tempdir().unwrap();
        let store = mxr_config::SecretStore::new(dir.path().join("secrets.toml"));

        let result = persist_credential(
            "IMAP",
            &store,
            "mxr/work-imap",
            "me@corp.com",
            "app-pw",
            |_, _, _| Err::<(), _>("keychain ACL denied"),
        );
        assert!(result.is_ok(), "keychain failure must not fail persist");

        assert_eq!(
            store
                .get("mxr/work-imap", "me@corp.com")
                .unwrap()
                .as_deref(),
            Some("app-pw")
        );
    }
}
