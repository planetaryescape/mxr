use super::HandlerResult;
use crate::llm_keys::{clean_key, provider_data, provider_from_data, status_of, LlmKeys};
use crate::state::{
    effective_llm_config, llm_fallback, llm_fallback_chain, llm_model_routes, AppState,
};
use mxr_llm::{LlmFeature, RouteProvider, RouteState, RouteView};
use mxr_protocol::{
    LlmEndpointStatusData, LlmFeatureStatusData, LlmKeyChangeData, LlmKeySecret, LlmKeySourceData,
    LlmKeyStatusData, LlmProviderData, LlmRouteStateData, LlmRouteStatusData, ResponseData,
};

pub(super) async fn reload_llm_config(state: &AppState) -> HandlerResult {
    state.reload_llm_config_from_disk().await?;
    Ok(ResponseData::Ack)
}

pub(super) async fn set_llm_key(
    state: &AppState,
    provider: LlmProviderData,
    key: &LlmKeySecret,
    dry_run: bool,
) -> HandlerResult {
    let key = clean_key(key.expose())?;
    let provider = provider_from_data(provider);
    if dry_run {
        let keys = LlmKeys::at_default_path();
        let after = status_of(provider, Some(keys.path()));
        return Ok(change(provider, true, true, after));
    }
    let after = tokio::task::spawn_blocking(move || {
        let keys = LlmKeys::at_default_path();
        keys.store(provider, &key)
            .map_err(|error| format!("couldn't store the {} key: {error}", provider.label()))?;
        Ok::<_, String>(keys.status(provider))
    })
    .await
    .map_err(|error| error.to_string())??;
    state.llm.route_health().forget_provider(provider);
    tracing::info!(provider = provider.key(), "LLM provider key stored");
    Ok(change(provider, false, true, after))
}

pub(super) async fn remove_llm_key(
    state: &AppState,
    provider: LlmProviderData,
    dry_run: bool,
) -> HandlerResult {
    let provider = provider_from_data(provider);
    if dry_run {
        let stored = tokio::task::spawn_blocking(move || {
            LlmKeys::at_default_path().status(provider).source == Some(LlmKeySourceData::Stored)
        })
        .await
        .map_err(|error| error.to_string())?;
        let after = LlmKeys::status_without_stored(provider);
        return Ok(change(provider, true, stored, after));
    }
    let (removed, after) = tokio::task::spawn_blocking(move || {
        let keys = LlmKeys::at_default_path();
        let removed = keys
            .remove(provider)
            .map_err(|error| format!("couldn't remove the {} key: {error}", provider.label()))?;
        Ok::<_, String>((removed, keys.status(provider)))
    })
    .await
    .map_err(|error| error.to_string())??;
    state.llm.route_health().forget_provider(provider);
    if removed {
        tracing::info!(provider = provider.key(), "LLM provider key removed");
    }
    Ok(change(provider, false, removed, after))
}

fn change(
    provider: RouteProvider,
    dry_run: bool,
    changed: bool,
    after: LlmKeyStatusData,
) -> ResponseData {
    ResponseData::LlmKeyChange {
        change: LlmKeyChangeData {
            provider: provider_data(provider),
            dry_run,
            changed,
            after,
        },
    }
}

pub(crate) fn base_model_routed(config: &mxr_config::LlmConfig) -> bool {
    llm_model_routes(&crate::state::base_llm_config(config)).is_some()
}

pub(crate) fn key_statuses() -> Vec<LlmKeyStatusData> {
    let keys = LlmKeys::at_default_path();
    RouteProvider::ALL
        .into_iter()
        .map(|provider| keys.status(provider))
        .collect()
}

pub(crate) fn feature_statuses(state: &AppState) -> Vec<LlmFeatureStatusData> {
    let config = state.config_snapshot().llm;
    let keys = LlmKeys::at_default_path();
    let demo = mxr_config::is_demo_instance();
    let now = chrono::Utc::now();
    let fallback = llm_fallback(&config).ok().flatten();
    LlmFeature::ALL
        .into_iter()
        .map(|feature| {
            let effective = effective_llm_config(&config, feature);
            let routes = (effective.enabled && !demo)
                .then(|| llm_model_routes(&effective))
                .flatten();
            let routed = routes.is_some();
            let blocked = state.llm.feature_block_reason(feature);
            let chain = (!demo && blocked.is_none())
                .then(|| llm_fallback_chain(&config, fallback.as_ref(), Some(feature), &effective))
                .flatten();
            let cloud = effective.enabled
                && !demo
                && (routed
                    || !mxr_llm::is_loopback_endpoint(&effective.base_url)
                    || chain
                        .as_ref()
                        .is_some_and(crate::state::LlmFallbackChain::has_cloud_target));
            let trailing_routes =
                |chain: &crate::state::LlmFallbackChain| -> Vec<mxr_llm::EndpointRoute> {
                    chain
                        .endpoints
                        .iter()
                        .map(|endpoint| {
                            mxr_llm::EndpointRoute::new(
                                &endpoint.base_url,
                                &endpoint.model,
                                &endpoint.api_key_env,
                            )
                        })
                        .collect()
                };
            let (statuses, endpoint, fallback_routes, fallback_endpoints) =
                match (routes, chain.as_ref()) {
                    (Some(routes), Some(chain)) if !chain.endpoints.is_empty() => {
                        let trailing = trailing_routes(chain);
                        let (route_list, endpoint_list) = mxr_llm::route_statuses_with_endpoints(
                            &routes,
                            &trailing,
                            &keys,
                            state.llm.route_health(),
                        );
                        (
                            route_list
                                .iter()
                                .map(|status| route_status_data(status, now))
                                .collect(),
                            None,
                            Vec::new(),
                            endpoint_list
                                .iter()
                                .map(|status| endpoint_status_data(status, now))
                                .collect(),
                        )
                    }
                    (Some(routes), _) => (
                        mxr_llm::route_statuses(&routes, &keys, state.llm.route_health())
                            .into_iter()
                            .map(|status| route_status_data(&status, now))
                            .collect(),
                        None,
                        Vec::new(),
                        Vec::new(),
                    ),
                    (None, Some(chain)) => {
                        let endpoint = mxr_llm::EndpointRoute::new(
                            &effective.base_url,
                            &effective.model,
                            &effective.api_key_env,
                        );
                        let trailing = trailing_routes(chain);
                        let (endpoint, routes, endpoint_list) =
                            mxr_llm::chain_statuses_with_endpoints(
                                &endpoint,
                                &chain.routes,
                                &trailing,
                                &keys,
                                state.llm.route_health(),
                            );
                        (
                            Vec::new(),
                            Some(endpoint_status_data(&endpoint, now)),
                            routes
                                .iter()
                                .map(|status| route_status_data(status, now))
                                .collect(),
                            endpoint_list
                                .iter()
                                .map(|status| endpoint_status_data(status, now))
                                .collect(),
                        )
                    }
                    (None, None) => (Vec::new(), None, Vec::new(), Vec::new()),
                };
            let cloud_withheld = fallback.as_ref().is_some_and(|full| {
                chain
                    .as_ref()
                    .is_some_and(|active| full.has_cloud_target() && !active.has_cloud_target())
            });
            let fallback_withheld = cloud_withheld.then(|| {
                "relationship data stays off the cloud fallback; set \
                 llm.allow_cloud_relationship_data=true to permit it"
                    .to_string()
            });
            LlmFeatureStatusData {
                feature: feature.key().to_string(),
                enabled: effective.enabled,
                model: effective.model.trim().to_string(),
                routed,
                cloud,
                base_url: (effective.enabled && !routed && !demo).then_some(effective.base_url),
                routes: statuses,
                blocked,
                endpoint,
                fallback: fallback_routes,
                fallback_endpoints,
                fallback_withheld,
            }
        })
        .collect()
}

fn endpoint_status_data(
    status: &mxr_llm::EndpointStatus,
    now: chrono::DateTime<chrono::Utc>,
) -> LlmEndpointStatusData {
    LlmEndpointStatusData {
        base_url: status.route.base_url.clone(),
        model: status.route.model.clone(),
        state: route_state_data(status.view.state),
        retry_at: retry_at(&status.view, now),
        reason: status.view.reason.map(|reason| reason.to_string()),
        next: status.next,
    }
}

fn route_state_data(state: RouteState) -> LlmRouteStateData {
    match state {
        RouteState::Ok => LlmRouteStateData::Ok,
        RouteState::Cooling => LlmRouteStateData::Cooling,
        RouteState::Broken => LlmRouteStateData::Broken,
        RouteState::Recovering => LlmRouteStateData::Recovering,
        RouteState::Probing => LlmRouteStateData::Probing,
    }
}

fn retry_at(
    view: &RouteView,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    matches!(view.state, RouteState::Cooling | RouteState::Broken)
        .then(|| now + chrono::Duration::from_std(view.retry_in).unwrap_or_default())
}

fn route_status_data(
    status: &mxr_llm::RouteStatus,
    now: chrono::DateTime<chrono::Utc>,
) -> LlmRouteStatusData {
    let state = if !status.key_present {
        LlmRouteStateData::NoKey
    } else {
        route_state_data(status.view.state)
    };
    LlmRouteStatusData {
        provider: provider_data(status.route.provider),
        model: status.route.model.clone(),
        state,
        retry_at: status
            .key_present
            .then(|| retry_at(&status.view, now))
            .flatten(),
        reason: status
            .key_present
            .then(|| status.view.reason.map(|reason| reason.to_string()))
            .flatten(),
        next: status.next,
    }
}
