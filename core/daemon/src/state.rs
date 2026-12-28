use mxr_core::id::AccountId;
use mxr_core::*;
use mxr_protocol::{
    AccountConfigData, AuthSessionData, AuthSessionId, IpcMessage, SyncProgressData,
};
use mxr_relationship::RelationshipServiceHandle;
use mxr_search::{SearchIndex, SearchServiceHandle};
use mxr_semantic::{SemanticEngine, SemanticServiceHandle};
use mxr_store::{ContactsRefreshHandle, Store};
use mxr_sync::SyncEngine;
use parking_lot::{Mutex as ParkingMutex, RwLock};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{
    broadcast, watch, Mutex as TokioMutex, Notify, OwnedMutexGuard, OwnedSemaphorePermit, Semaphore,
};
use tokio::task::JoinHandle;

type AttachmentMaterializationKey = (mxr_core::MessageId, mxr_core::AttachmentId);
type AttachmentMaterializationLock = Arc<TokioMutex<()>>;

pub(crate) struct ProviderSetup {
    pub providers: HashMap<AccountId, Arc<dyn MailSyncProvider>>,
    pub send_providers: HashMap<AccountId, Arc<dyn MailSendProvider>>,
    pub default_provider: Option<Arc<dyn MailSyncProvider>>,
    pub default_send_provider: Option<Arc<dyn MailSendProvider>>,
}

pub(crate) struct ProviderRuntime {
    pub providers: HashMap<AccountId, Arc<dyn MailSyncProvider>>,
    pub send_providers: HashMap<AccountId, Arc<dyn MailSendProvider>>,
    pub default_provider: Option<Arc<dyn MailSyncProvider>>,
    pub default_send_provider: Option<Arc<dyn MailSendProvider>>,
}

struct NamedTaskHandle {
    name: String,
    handle: JoinHandle<()>,
}

fn log_service_shutdown_result<E: std::fmt::Display>(
    service: &'static str,
    result: std::result::Result<std::result::Result<(), E>, tokio::time::error::Elapsed>,
) {
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(service, %error, "service shutdown signal failed"),
        Err(_) => tracing::warn!(service, "service shutdown signal timed out"),
    }
}

#[derive(Default)]
struct RuntimeTasks {
    search_worker: ParkingMutex<Option<JoinHandle<()>>>,
    semantic_worker: ParkingMutex<Option<JoinHandle<()>>>,
    relationship_worker: ParkingMutex<Option<JoinHandle<()>>>,
    contacts_refresh_worker: ParkingMutex<Option<JoinHandle<()>>>,
    sync_loops: ParkingMutex<HashMap<AccountId, JoinHandle<()>>>,
    idle_loops: ParkingMutex<HashMap<AccountId, JoinHandle<()>>>,
    snooze_loop: ParkingMutex<Option<JoinHandle<()>>>,
    auto_reminders_loop: ParkingMutex<Option<JoinHandle<()>>>,
    todo_loop: ParkingMutex<Option<JoinHandle<()>>>,
    microsoft_todo_loop: ParkingMutex<Option<JoinHandle<()>>>,
    records_loop: ParkingMutex<Option<JoinHandle<()>>>,
    scheduled_sends_loop: ParkingMutex<Option<JoinHandle<()>>>,
    draft_sync_loop: ParkingMutex<Option<JoinHandle<()>>>,
    reply_pair_reconciler: ParkingMutex<Option<JoinHandle<()>>>,
    contacts_refresher: ParkingMutex<Option<JoinHandle<()>>>,
    wrapped_warmer: ParkingMutex<Option<JoinHandle<()>>>,
    startup_maintenance: ParkingMutex<Option<JoinHandle<()>>>,
    bridge_loop: ParkingMutex<Option<JoinHandle<()>>>,
    extra_tasks: ParkingMutex<Vec<NamedTaskHandle>>,
}

impl RuntimeTasks {
    fn set_search_worker(&self, handle: JoinHandle<()>) {
        *self.search_worker.lock() = Some(handle);
    }

    fn set_semantic_worker(&self, handle: JoinHandle<()>) {
        *self.semantic_worker.lock() = Some(handle);
    }

    fn set_relationship_worker(&self, handle: JoinHandle<()>) {
        *self.relationship_worker.lock() = Some(handle);
    }

    fn set_contacts_refresh_worker(&self, handle: JoinHandle<()>) {
        *self.contacts_refresh_worker.lock() = Some(handle);
    }

    fn register_sync_loop(&self, account_id: AccountId, handle: JoinHandle<()>) {
        self.sync_loops.lock().insert(account_id, handle);
    }

    fn register_idle_loop(&self, account_id: AccountId, handle: JoinHandle<()>) {
        self.idle_loops.lock().insert(account_id, handle);
    }

    fn finish_sync_loop(&self, account_id: &AccountId) {
        self.sync_loops.lock().remove(account_id);
    }

    fn finish_idle_loop(&self, account_id: &AccountId) {
        self.idle_loops.lock().remove(account_id);
    }

    fn set_snooze_loop(&self, handle: JoinHandle<()>) {
        *self.snooze_loop.lock() = Some(handle);
    }

    fn set_auto_reminders_loop(&self, handle: JoinHandle<()>) {
        *self.auto_reminders_loop.lock() = Some(handle);
    }

    fn set_todo_loop(&self, handle: JoinHandle<()>) {
        *self.todo_loop.lock() = Some(handle);
    }

    fn set_microsoft_todo_loop(&self, handle: JoinHandle<()>) {
        *self.microsoft_todo_loop.lock() = Some(handle);
    }

    fn set_records_loop(&self, handle: JoinHandle<()>) {
        *self.records_loop.lock() = Some(handle);
    }

    fn set_scheduled_sends_loop(&self, handle: JoinHandle<()>) {
        *self.scheduled_sends_loop.lock() = Some(handle);
    }

    fn set_draft_sync_loop(&self, handle: JoinHandle<()>) {
        *self.draft_sync_loop.lock() = Some(handle);
    }

    fn set_reply_pair_reconciler(&self, handle: JoinHandle<()>) {
        *self.reply_pair_reconciler.lock() = Some(handle);
    }

    fn set_contacts_refresher(&self, handle: JoinHandle<()>) {
        *self.contacts_refresher.lock() = Some(handle);
    }

    fn set_wrapped_warmer(&self, handle: JoinHandle<()>) {
        *self.wrapped_warmer.lock() = Some(handle);
    }

    fn set_startup_maintenance(&self, handle: JoinHandle<()>) {
        *self.startup_maintenance.lock() = Some(handle);
    }

    fn set_bridge_loop(&self, handle: JoinHandle<()>) {
        *self.bridge_loop.lock() = Some(handle);
    }

    fn push_extra_task(&self, name: &str, handle: JoinHandle<()>) {
        self.extra_tasks.lock().push(NamedTaskHandle {
            name: name.to_string(),
            handle,
        });
    }

    /// Take a registered task handle out of its slot, holding the lock only for
    /// the `take()` itself so the guard never spans the caller's control flow.
    fn take_named(
        slot: &ParkingMutex<Option<JoinHandle<()>>>,
        name: &str,
    ) -> Option<NamedTaskHandle> {
        slot.lock().take().map(|handle| NamedTaskHandle {
            name: name.to_string(),
            handle,
        })
    }

    fn take_all(&self) -> Vec<NamedTaskHandle> {
        let mut handles = Vec::new();

        handles.extend(Self::take_named(&self.search_worker, "search_worker"));
        handles.extend(Self::take_named(&self.semantic_worker, "semantic_worker"));
        handles.extend(Self::take_named(
            &self.relationship_worker,
            "relationship_worker",
        ));
        handles.extend(Self::take_named(
            &self.contacts_refresh_worker,
            "contacts_refresh_worker",
        ));
        handles.extend(Self::take_named(&self.snooze_loop, "snooze_loop"));
        handles.extend(Self::take_named(
            &self.auto_reminders_loop,
            "auto_reminders_loop",
        ));
        handles.extend(Self::take_named(&self.todo_loop, "todo_loop"));
        handles.extend(Self::take_named(
            &self.microsoft_todo_loop,
            "microsoft_todo_loop",
        ));
        handles.extend(Self::take_named(&self.records_loop, "records_loop"));
        handles.extend(Self::take_named(
            &self.scheduled_sends_loop,
            "scheduled_sends_loop",
        ));
        handles.extend(Self::take_named(&self.draft_sync_loop, "draft_sync_loop"));
        handles.extend(Self::take_named(
            &self.reply_pair_reconciler,
            "reply_pair_reconciler",
        ));
        handles.extend(Self::take_named(
            &self.contacts_refresher,
            "contacts_refresher",
        ));
        handles.extend(Self::take_named(&self.wrapped_warmer, "wrapped_warmer"));
        handles.extend(Self::take_named(
            &self.startup_maintenance,
            "startup_maintenance",
        ));
        handles.extend(Self::take_named(&self.bridge_loop, "bridge_loop"));

        for (account_id, handle) in self.sync_loops.lock().drain() {
            handles.push(NamedTaskHandle {
                name: format!("sync_loop:{account_id}"),
                handle,
            });
        }
        for (account_id, handle) in self.idle_loops.lock().drain() {
            handles.push(NamedTaskHandle {
                name: format!("idle_loop:{account_id}"),
                handle,
            });
        }
        handles.extend(self.extra_tasks.lock().drain(..));

        handles
    }
}

/// Build the configured LLM provider. Returns a `NoopProvider` when
/// LLM is disabled in config; a `RoutedProvider` when the model is one mxr
/// routes itself (`claude-*` through Anthropic and `gpt-*` through OpenAI, each then OpenRouter, using the
/// keys stored with `mxr llm key set`); otherwise an
/// `OpenAiCompatibleProvider` pointed at the configured `base_url`
/// (Ollama / LM Studio / OpenAI / etc.). That one reads its API key from
/// `api_key_env` — keeping the secret out of the config file itself.
///
/// When the daemon is bound to the demo instance, every feature is routed
/// through `DemoLlmProvider` instead. That short-circuits all outbound LLM
/// traffic so a demo runs fully offline and can never spend the user's
/// real-account API key by accident, even if `[llm]` is configured.
///
/// With a `chain` (from `[llm.fallback]`, see [`llm_fallback_chain`]) a
/// model `base_url` serves becomes the first route of a `RoutedProvider`,
/// the hosted fallback's routes behind it; an empty chain keeps the
/// endpoint alone but under route health (a feature whose data must not
/// reach the fallback). `chain` is ignored for a model mxr routes itself.
fn fallback_endpoint_targets(
    endpoints: &[LlmFallbackEndpoint],
    default_context_window: u32,
    timeout: std::time::Duration,
) -> Vec<mxr_llm::EndpointTargetConfig> {
    endpoints
        .iter()
        .map(|endpoint| {
            let api_key_env = endpoint.api_key_env.trim();
            let api_key = if api_key_env.is_empty() {
                None
            } else {
                std::env::var(api_key_env).ok().filter(|s| !s.is_empty())
            };
            mxr_llm::EndpointTargetConfig {
                config: mxr_llm::OpenAiCompatibleConfig {
                    base_url: endpoint.base_url.clone(),
                    api_key,
                    model: endpoint.model.clone(),
                    context_window: endpoint.context_window.unwrap_or(default_context_window),
                    request_timeout: timeout,
                },
                api_key_env: endpoint.api_key_env.clone(),
            }
        })
        .collect()
}

pub(crate) fn build_llm_provider(
    config: &mxr_config::EffectiveLlmConfig,
    chain: Option<&LlmFallbackChain>,
    health: &mxr_llm::RouteHealth,
) -> Arc<dyn mxr_llm::LlmProvider> {
    if mxr_config::is_demo_instance() {
        return Arc::new(mxr_llm::DemoLlmProvider::new());
    }
    if !config.enabled {
        return Arc::new(mxr_llm::NoopProvider);
    }
    let timeout = std::time::Duration::from_secs(config.request_timeout_secs);
    if let Some(routes) = llm_model_routes(config) {
        let mut routed = mxr_llm::RoutedProviderConfig::new(
            config.model.trim().to_string(),
            routes,
            config.context_window,
            timeout,
            Arc::new(crate::llm_keys::LlmKeys::at_default_path()),
            health.clone(),
        );
        if let Some(chain) = chain {
            routed.fallback_endpoints =
                fallback_endpoint_targets(&chain.endpoints, config.context_window, timeout);
        }
        return Arc::new(mxr_llm::RoutedProvider::new(routed));
    }
    let api_key_env = config.api_key_env.trim();
    let api_key = if api_key_env.is_empty() {
        None
    } else {
        std::env::var(api_key_env).ok().filter(|s| !s.is_empty())
    };
    let endpoint = mxr_llm::OpenAiCompatibleConfig {
        base_url: config.base_url.clone(),
        api_key,
        model: config.model.clone(),
        context_window: config.context_window,
        request_timeout: timeout,
    };
    let Some(chain) = chain else {
        return Arc::new(mxr_llm::OpenAiCompatibleProvider::new(endpoint));
    };
    let mut routed = mxr_llm::RoutedProviderConfig::new(
        chain.model.clone(),
        chain.routes.clone(),
        chain.context_window.unwrap_or(config.context_window),
        timeout,
        Arc::new(crate::llm_keys::LlmKeys::at_default_path()),
        health.clone(),
    );
    routed.endpoint = Some(endpoint);
    routed.endpoint_api_key_env = config.api_key_env.clone();
    routed.fallback_endpoints =
        fallback_endpoint_targets(&chain.endpoints, config.context_window, timeout);
    Arc::new(mxr_llm::RoutedProvider::new(routed))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmFallbackEndpoint {
    pub base_url: String,
    pub model: String,
    pub api_key_env: String,
    pub context_window: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmFallbackChain {
    pub model: String,
    pub routes: Vec<mxr_llm::Route>,
    pub context_window: Option<u32>,
    pub endpoints: Vec<LlmFallbackEndpoint>,
}

impl LlmFallbackChain {
    fn withheld(&self) -> Self {
        Self {
            routes: Vec::new(),
            endpoints: self
                .endpoints
                .iter()
                .filter(|endpoint| mxr_llm::is_loopback_endpoint(&endpoint.base_url))
                .cloned()
                .collect(),
            ..self.clone()
        }
    }

    pub(crate) fn has_cloud_target(&self) -> bool {
        !self.routes.is_empty()
            || self
                .endpoints
                .iter()
                .any(|endpoint| !mxr_llm::is_loopback_endpoint(&endpoint.base_url))
    }
}

pub fn llm_fallback(
    config: &mxr_config::LlmConfig,
) -> std::result::Result<Option<LlmFallbackChain>, String> {
    let Some(fallback) = &config.fallback else {
        return Ok(None);
    };
    let mut endpoints = Vec::with_capacity(fallback.endpoints.len());
    for (index, endpoint) in fallback.endpoints.iter().enumerate() {
        let base_url = endpoint.base_url.trim();
        if base_url.is_empty() {
            return Err(format!(
                "llm.fallback.endpoints[{index}].base_url is empty; set an endpoint URL or remove the entry"
            ));
        }
        if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
            return Err(format!(
                "llm.fallback.endpoints[{index}].base_url `{base_url}` must start with http:// or https://"
            ));
        }
        let model = endpoint.model.trim();
        if model.is_empty() {
            return Err(format!(
                "llm.fallback.endpoints[{index}].model is empty; name a model served by {base_url} or remove the entry"
            ));
        }
        if endpoint.context_window == Some(0) {
            return Err(format!(
                "llm.fallback.endpoints[{index}].context_window is 0; set the model's window or remove the key"
            ));
        }
        endpoints.push(LlmFallbackEndpoint {
            base_url: base_url.to_string(),
            model: model.to_string(),
            api_key_env: endpoint.api_key_env.trim().to_string(),
            context_window: endpoint.context_window,
        });
    }
    let model = fallback.model.trim();
    let routes = if model.is_empty() {
        if endpoints.is_empty() {
            return Err(format!(
                "llm.fallback.model is empty; name a hosted model such as {} or remove [llm.fallback]",
                mxr_config::DEFAULT_LLM_FALLBACK_MODEL
            ));
        }
        Vec::new()
    } else {
        let Some(routes) = mxr_llm::routes_for_model(model, mxr_llm::Endpoint::Default) else {
            return Err(format!(
                "llm.fallback.model `{model}` is not a hosted model mxr can route: use an OpenAI id \
                 (gpt-6-luna), an Anthropic id (claude-haiku-5-5) or an OpenRouter vendor/model id, \
                 or remove [llm.fallback]"
            ));
        };
        routes
    };
    if fallback.context_window == Some(0) {
        return Err(
            "llm.fallback.context_window is 0; set the fallback model's window or remove the key"
                .to_string(),
        );
    }
    Ok(Some(LlmFallbackChain {
        model: model.to_string(),
        routes,
        context_window: fallback.context_window,
        endpoints,
    }))
}

pub(crate) fn llm_fallback_chain(
    config: &mxr_config::LlmConfig,
    fallback: Option<&LlmFallbackChain>,
    feature: Option<mxr_llm::LlmFeature>,
    effective: &mxr_config::EffectiveLlmConfig,
) -> Option<LlmFallbackChain> {
    let fallback = fallback?;
    if !effective.enabled {
        return None;
    }
    let withheld =
        feature.is_some_and(relationship_data_feature) && !config.allow_cloud_relationship_data;
    if llm_model_routes(effective).is_some() {
        if fallback.endpoints.is_empty() {
            return None;
        }
        let endpoints_only = LlmFallbackChain {
            model: String::new(),
            routes: Vec::new(),
            context_window: None,
            endpoints: fallback.endpoints.clone(),
        };
        return Some(if withheld {
            endpoints_only.withheld()
        } else {
            endpoints_only
        });
    }
    Some(if withheld {
        fallback.withheld()
    } else {
        fallback.clone()
    })
}

/// [`llm_fallback`], with an unusable fallback logged and left out: the
/// daemon still runs every feature on its own model.
fn usable_llm_fallback(config: &mxr_config::LlmConfig) -> Option<LlmFallbackChain> {
    llm_fallback(config).unwrap_or_else(|error| {
        tracing::warn!(%error, "LLM fallback not used");
        None
    })
}

/// Why a locked config update did not happen.
enum ConfigChangeError {
    /// The file couldn't be locked, read or written.
    Failed(mxr_config::ConfigError),
    /// The change looked at the current config and said no.
    Refused(String),
}

impl From<mxr_config::ConfigError> for ConfigChangeError {
    fn from(error: mxr_config::ConfigError) -> Self {
        Self::Failed(error)
    }
}

/// The providers a model goes through when mxr routes it itself, or `None`
/// when `llm.base_url` serves it. A `base_url` other than the default is the
/// user's own server, whose model names are theirs.
pub(crate) fn llm_model_routes(
    config: &mxr_config::EffectiveLlmConfig,
) -> Option<Vec<mxr_llm::Route>> {
    let default_url = mxr_config::LlmConfig::default().base_url;
    let url = config.base_url.trim().trim_end_matches('/');
    let endpoint = if url.is_empty() || url == default_url.trim_end_matches('/') {
        mxr_llm::Endpoint::Default
    } else if mxr_llm::is_loopback_endpoint(url) {
        mxr_llm::Endpoint::Local
    } else {
        mxr_llm::Endpoint::Remote
    };
    mxr_llm::routes_for_model(&config.model, endpoint)
}

pub(crate) fn base_llm_config(config: &mxr_config::LlmConfig) -> mxr_config::EffectiveLlmConfig {
    mxr_config::EffectiveLlmConfig {
        enabled: config.enabled,
        base_url: config.base_url.clone(),
        model: config.model.clone(),
        api_key_env: config.api_key_env.clone(),
        context_window: config.context_window,
        request_timeout_secs: config.request_timeout_secs,
    }
}

pub(crate) fn build_llm_runtime(config: &mxr_config::LlmConfig) -> Arc<mxr_llm::LlmRuntime> {
    let health = mxr_llm::RouteHealth::default();
    let runtime = Arc::new(mxr_llm::LlmRuntime::with_route_health(
        Arc::new(mxr_llm::NoopProvider),
        health,
    ));
    apply_llm_config_to_runtime(&runtime, config);
    runtime
}

fn apply_llm_config_to_runtime(runtime: &Arc<mxr_llm::LlmRuntime>, config: &mxr_config::LlmConfig) {
    let health = runtime.route_health().clone();
    let fallback = usable_llm_fallback(config);
    let base = base_llm_config(config);
    let base_chain = llm_fallback_chain(config, fallback.as_ref(), None, &base);
    let base_provider = build_llm_provider(&base, base_chain.as_ref(), &health);
    runtime.set_background_timeout(std::time::Duration::from_secs(
        config.background_request_timeout_secs,
    ));
    let mut providers = HashMap::<mxr_llm::LlmFeature, Arc<dyn mxr_llm::LlmProvider>>::new();
    let mut blocked = HashMap::<mxr_llm::LlmFeature, String>::new();
    for (feature, override_config) in llm_override_entries(&config.overrides) {
        let effective = config.effective_override(override_config);
        if let Some(reason) = relationship_data_block_reason(feature, config, &effective) {
            blocked.insert(feature, reason);
            continue;
        }
        let chain = llm_fallback_chain(config, fallback.as_ref(), Some(feature), &effective);
        providers.insert(
            feature,
            build_llm_provider(&effective, chain.as_ref(), &health),
        );
    }
    for feature in relationship_data_features() {
        if providers.contains_key(&feature) || blocked.contains_key(&feature) {
            continue;
        }
        if let Some(reason) = relationship_data_block_reason(feature, config, &base) {
            blocked.insert(feature, reason);
            continue;
        }
        let chain = llm_fallback_chain(config, fallback.as_ref(), Some(feature), &base);
        if chain != base_chain {
            providers.insert(feature, build_llm_provider(&base, chain.as_ref(), &health));
        }
    }
    runtime.install(base_provider, providers, blocked);
}

/// The features `[llm.compose] model` serves when it is set, in place of
/// their per-feature overrides.
pub(crate) const DRAFTING_FEATURES: [mxr_llm::LlmFeature; 4] = [
    mxr_llm::LlmFeature::DraftAssist,
    mxr_llm::LlmFeature::DraftNew,
    mxr_llm::LlmFeature::DraftRefine,
    mxr_llm::LlmFeature::HumanizeRewrite,
];

/// `[llm.compose] model`, when it is set and `feature` drafts.
pub(crate) fn compose_model_for(
    config: &mxr_config::LlmConfig,
    feature: mxr_llm::LlmFeature,
) -> Option<&str> {
    DRAFTING_FEATURES
        .contains(&feature)
        .then(|| config.compose.as_ref()?.model.as_deref())
        .flatten()
        .map(str::trim)
        .filter(|model| !model.is_empty())
}

/// The settings a feature runs with: `[llm.compose] model` on the base `[llm]`
/// for a drafting feature when it is set, otherwise the feature's
/// `[llm.overrides.<feature>]` section over the base `[llm]`.
pub(crate) fn effective_llm_config(
    config: &mxr_config::LlmConfig,
    feature: mxr_llm::LlmFeature,
) -> mxr_config::EffectiveLlmConfig {
    if let Some(model) = compose_model_for(config, feature) {
        let mut effective = base_llm_config(config);
        effective.model = model.to_string();
        return effective;
    }
    llm_override_entries(&config.overrides)
        .into_iter()
        .find(|(overridden, _)| *overridden == feature)
        .map_or_else(
            || base_llm_config(config),
            |(_, override_config)| config.effective_override(override_config),
        )
}

fn llm_override_entries(
    overrides: &mxr_config::LlmOverrides,
) -> Vec<(mxr_llm::LlmFeature, &mxr_config::LlmOverrideConfig)> {
    use mxr_llm::LlmFeature;
    [
        (LlmFeature::Summarize, overrides.summarize.as_ref()),
        (
            LlmFeature::RelationshipSummary,
            overrides.relationship_summary.as_ref(),
        ),
        (LlmFeature::Commitments, overrides.commitments.as_ref()),
        (
            LlmFeature::Asks,
            overrides.asks.as_ref().or(overrides.commitments.as_ref()),
        ),
        (LlmFeature::DraftAssist, overrides.draft_assist.as_ref()),
        (LlmFeature::DraftNew, overrides.draft_new.as_ref()),
        (LlmFeature::DraftRefine, overrides.draft_refine.as_ref()),
        (
            LlmFeature::HumanizeRewrite,
            overrides.humanize_rewrite.as_ref(),
        ),
        (
            LlmFeature::AnswerCoverage,
            overrides.answer_coverage.as_ref(),
        ),
        (LlmFeature::ArchiveAsk, overrides.archive_ask.as_ref()),
        (LlmFeature::DecisionLog, overrides.decision_log.as_ref()),
        (LlmFeature::Briefing, overrides.briefing.as_ref()),
        (
            LlmFeature::DeliveryExtraction,
            overrides.delivery_extraction.as_ref(),
        ),
        (LlmFeature::Assistant, overrides.assistant.as_ref()),
    ]
    .into_iter()
    .filter_map(|(feature, config)| config.map(|config| (feature, config)))
    .collect()
}

fn relationship_data_feature(feature: mxr_llm::LlmFeature) -> bool {
    matches!(
        feature,
        mxr_llm::LlmFeature::RelationshipSummary
            | mxr_llm::LlmFeature::Commitments
            | mxr_llm::LlmFeature::Asks
            | mxr_llm::LlmFeature::AnswerCoverage
            | mxr_llm::LlmFeature::ArchiveAsk
            | mxr_llm::LlmFeature::DecisionLog
            | mxr_llm::LlmFeature::Briefing
            | mxr_llm::LlmFeature::Assistant
    )
}

fn relationship_data_features() -> [mxr_llm::LlmFeature; 8] {
    [
        mxr_llm::LlmFeature::RelationshipSummary,
        mxr_llm::LlmFeature::Commitments,
        mxr_llm::LlmFeature::Asks,
        mxr_llm::LlmFeature::AnswerCoverage,
        mxr_llm::LlmFeature::ArchiveAsk,
        mxr_llm::LlmFeature::DecisionLog,
        mxr_llm::LlmFeature::Briefing,
        mxr_llm::LlmFeature::Assistant,
    ]
}

fn relationship_data_block_reason(
    feature: mxr_llm::LlmFeature,
    config: &mxr_config::LlmConfig,
    effective: &mxr_config::EffectiveLlmConfig,
) -> Option<String> {
    if relationship_data_feature(feature)
        && effective.enabled
        && !config.allow_cloud_relationship_data
        && (llm_model_routes(effective).is_some()
            || !mxr_llm::is_loopback_endpoint(&effective.base_url))
    {
        let endpoint = if llm_model_routes(effective).is_some() {
            format!("hosted provider (model {})", effective.model)
        } else {
            format!("endpoint {}", effective.base_url)
        };
        return Some(format!(
            "{feature:?} points at non-local {endpoint}; set llm.allow_cloud_relationship_data=true to permit relationship data"
        ));
    }
    None
}

/// Whether mail beyond the conversation at hand (the user's other emails,
/// relationship summaries, habits measured from their sent mail) may go to
/// `llm`, the provider pinned for this request: always for a local endpoint,
/// otherwise only with `llm.allow_cloud_relationship_data`. The same rule
/// that blocks the relationship features outright, applied to what a draft
/// prompt carries. Decided from the pinned provider, not the config, so the
/// decision, the call and the disclosure all describe one endpoint.
pub(crate) fn relationship_data_allowed(
    config: &mxr_config::LlmConfig,
    llm: &mxr_llm::PinnedLlm,
) -> bool {
    config.allow_cloud_relationship_data || llm_endpoint_is_local(llm)
}

/// Whether the pinned provider answers on this machine, for what
/// model-written text may carry and how it is labelled. No endpoint
/// (disabled, demo, tests) means nothing leaves the machine; a provider that
/// chooses among hosted APIs has no URL to inspect and still leaves it.
pub(crate) fn llm_endpoint_is_local(llm: &mxr_llm::PinnedLlm) -> bool {
    mxr_config::is_demo_instance() || !llm.leaves_machine()
}

/// Where the answer labelled `answered_model` was written, for the label a
/// client shows. Unlike [`llm_endpoint_is_local`], which decides what may be
/// sent, this follows the route that answered: a local endpoint with a hosted
/// fallback behind it is local when the endpoint answered.
pub(crate) fn llm_answer_locality(
    llm: &mxr_llm::PinnedLlm,
    answered_model: &str,
) -> mxr_protocol::AiLocalityData {
    if mxr_config::is_demo_instance() || llm.answered_on_this_machine(answered_model) {
        mxr_protocol::AiLocalityData::Local
    } else {
        mxr_protocol::AiLocalityData::Cloud
    }
}

/// Key for the in-memory `Wrapped` summary cache. Disambiguates by
/// account scope (`None` = "all accounts") and the human label.
///
/// `since_unix`/`until_unix` are intentionally NOT in the key: for
/// live windows ("year-to-date", "last 30 days") `until_unix` shifts
/// with `now()` on every request, which used to make the cache miss
/// 100% of the time. The label encodes the window semantics
/// uniquely ("2024" vs "last 30 days" vs "2026 year-to-date") so it
/// is the right primary key. The TTL — and the background warmer —
/// keep entries fresh enough.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct WrappedCacheKey {
    pub account_id: Option<AccountId>,
    pub label: String,
}

/// TTL for the daemon-side `Wrapped` summary cache. The background
/// `wrapped_warmer_loop` re-primes the default-window entry on a
/// shorter cadence than this so opening the Wrapped tab is normally
/// instant. Bound at 30 minutes so a cache hit on a non-warmed
/// window (e.g. an arbitrary `--year`) still reflects roughly
/// current data.
pub(crate) const WRAPPED_CACHE_TTL: Duration = Duration::from_secs(30 * 60);

/// How many events the daemon's broadcast channel holds for a slow client
/// before it drops the oldest and tells that client to resync.
pub(crate) const EVENT_CHANNEL_CAPACITY: usize = 256;

pub struct AppState {
    _daemon_lock: Option<std::fs::File>,
    pub(crate) remote_lifecycle: crate::remote_lifecycle::Lifecycle,
    pub(crate) restore_pending: std::sync::atomic::AtomicBool,
    /// An in-memory test state's attachment folder, deleted with the state so
    /// test runs don't fill the temp directory.
    #[cfg(test)]
    _test_attachment_dir: Option<tempfile::TempDir>,
    pub store: Arc<Store>,
    /// Static locale resolved once at daemon startup from `MXR_LOCALE` env
    /// var or config `locale` key. Handlers reference this for subject and
    /// body construction in iCal REPLY emails. Default `&EN`.
    pub locale: &'static mxr_core::i18n::Locale,
    /// User-activity recorder. Single seam between the IPC dispatcher and
    /// the `user_activity` table. Failures here are observability-only.
    pub activity: crate::activity::Recorder,
    pub search: SearchServiceHandle,
    pub semantic: SemanticServiceHandle,
    pub(crate) sorting_power_saving: ParkingMutex<Option<mxr_core::types::IndexingPowerSaving>>,
    pub relationship: RelationshipServiceHandle,
    pub contacts_refresh: ContactsRefreshHandle,
    /// LLM provider for thread summarisation and draft assist. Always
    /// present; defaults to `NoopProvider` when LLM is disabled in
    /// config so callers can return `LlmDisabled` without `Option`
    /// gymnastics.
    pub llm: Arc<mxr_llm::LlmRuntime>,
    /// Where the LLM background breaker and attempt ledger are saved across
    /// restarts. `None` for test states and the demo, which never write it.
    pub(crate) llm_state_path: Option<std::path::PathBuf>,
    pub sync_engine: Arc<SyncEngine>,
    /// Account-owned address cache. SyncEngine consults this for direction
    /// classification; handlers refresh it after every mutation through
    /// `account_addresses`. See Slice 8 in the analytics plan.
    pub account_addresses: Arc<mxr_core::types::InMemoryAccountAddressLookup>,
    /// Sweep dry runs waiting to be committed, by preview token.
    pub(crate) rule_mutation_gate: TokioMutex<()>,
    pub(crate) treatment_previews: crate::handler::rule_treatment::TreatmentPreviews,
    pub(crate) sweep_previews: crate::handler::places::SweepPreviews,
    pub(crate) purge_previews: crate::handler::mutations::PurgePreviews,
    pub(crate) selection_previews: crate::handler::selection_jobs::SelectionPreviews,
    pub(crate) category_rule_previews: crate::handler::category_rules::CategoryRulePreviews,
    pub(crate) category_previews: crate::handler::categories::CategoryPreviews,
    /// Writing-help proposals waiting to be accepted (`ComposeAssist`).
    pub(crate) compose_proposals: crate::handler::compose_proposals::ComposeProposals,
    pub(crate) sweep_gate: crate::handler::places::SweepGate,
    /// Conversations waiting for a list-row gist (`GetThreadGists`).
    pub(crate) gist_queue: crate::handler::thread_gists::GistQueue,
    pub(crate) companion_apps: crate::companion_apps::CompanionApps,
    /// The in-app assistant's running turns and its tools.
    pub(crate) assistant: crate::assistant::AssistantRuntime,
    runtime: RwLock<ProviderRuntime>,
    draft_operation_locks: ParkingMutex<HashMap<mxr_core::DraftId, Arc<TokioMutex<()>>>>,
    /// Held across a move to Todos' open-to-do check and insert, so two
    /// overlapping moves of one email cannot both pass the check.
    todo_move_locks: ParkingMutex<HashMap<mxr_core::MessageId, Arc<TokioMutex<()>>>>,
    attachment_materialization_locks:
        ParkingMutex<HashMap<AttachmentMaterializationKey, AttachmentMaterializationLock>>,
    pub(crate) archive_runners: ParkingMutex<HashMap<String, Arc<Notify>>>,
    pub(crate) asks_llm_active: ParkingMutex<HashSet<AccountId>>,
    pub(crate) importance_watch_active: ParkingMutex<HashSet<AccountId>>,
    provider_operation_locks: ParkingMutex<HashMap<AccountId, Arc<TokioMutex<()>>>>,
    /// Held by a mutation's search reindex from its store reads through its
    /// commit, so the last commit always comes from the freshest read. Holds
    /// the ids a reindex skipped and could not mark in the store either, for
    /// the next reindex to retry.
    pub(crate) search_reindex: TokioMutex<HashSet<mxr_core::MessageId>>,
    pub(crate) forget_drain: crate::message_deletion::ForgetDrainGate,
    sync_loop_accounts: ParkingMutex<HashSet<AccountId>>,
    /// Phase 3.1: tracks which accounts already have an IDLE watcher
    /// loop spawned. Mirrors `sync_loop_accounts` so a config reload
    /// doesn't double-spawn watchers.
    idle_loop_accounts: ParkingMutex<HashSet<AccountId>>,
    /// Phase 3.1: per-account `Notify` the IDLE watcher signals when
    /// the server pushes EXISTS / EXPUNGE / equivalent. The sync loop
    /// races this against its periodic timer so a notification wakes
    /// the next sync within a tick instead of waiting for the poll
    /// interval.
    idle_notifies: ParkingMutex<HashMap<AccountId, Arc<Notify>>>,
    pub event_tx: broadcast::Sender<IpcMessage>,
    pub(crate) event_changes: crate::event_changes::EventChangeLog,
    /// Accounts whose current sync failure has already produced an alert.
    /// Cleared only by a successful sync event.
    pub(crate) sync_error_chimes: crate::chimes::SyncErrorChimes,
    pub start_time: Instant,
    /// Memoized reply quoted-text per message. Bodies are immutable
    /// post-sync, so this never needs invalidation. Lets `PrepareReply`
    /// skip rendering on the second hit for the same message — drives
    /// the "blazing fast `r`/`a`" UX in the TUI. Returned values are
    /// shared via `Arc` so the cache lookup is O(1) and lock-free
    /// after the first render.
    pub reply_context_cache: ParkingMutex<HashMap<MessageId, Arc<String>>>,
    /// 60s in-memory cache for `Wrapped` summaries. See
    /// `WrappedCacheKey` and `WRAPPED_CACHE_TTL` above.
    wrapped_cache: ParkingMutex<HashMap<WrappedCacheKey, (Instant, Arc<types::WrappedSummary>)>>,
    wrapped_last_read: ParkingMutex<Option<Instant>>,
    /// Bumped by every clear. A summary is cached only under the generation it
    /// was computed under, so one that started before a clear cannot repopulate
    /// the cache after it.
    wrapped_generation: std::sync::atomic::AtomicU64,
    /// Ready-made Now, rail and mode views; see `handler::mode_cache`.
    pub(crate) mode_cache: crate::handler::mode_cache::ModeCache,
    /// Decoded thread facts, checked against source clocks on every access.
    pub(crate) history_cache: crate::handler::messages::HistoryCache,
    /// Set on the first successful sync after daemon start when the
    /// one-shot heavy analytics repair (reply_pairs backfill from
    /// existing messages) has run. Subsequent syncs only run the
    /// cheap incremental steps. Reset by daemon restart, which is
    /// the right cadence for "post-upgrade rescan" — a release that
    /// changes derived columns will start a fresh daemon process.
    pub analytics_startup_repair_done: std::sync::atomic::AtomicBool,
    /// Guards the one-shot warm-up after the first sync batch. Startup and the
    /// end of an initial backfill may still force another warm-up because they
    /// can publish a new Tantivy reader generation.
    lexical_search_warmed: std::sync::atomic::AtomicBool,
    /// Index path when the opened lexical index was built from older text than
    /// the reader now produces. Startup maintenance rebuilds it and then records
    /// the current content version there.
    pub(crate) lexical_content_stale: std::sync::OnceLock<std::path::PathBuf>,
    config: RwLock<mxr_config::MxrConfig>,
    pub(crate) assessment_config_gate: tokio::sync::RwLock<()>,
    pub(crate) sender_facts_gate: tokio::sync::RwLock<()>,
    shutdown_tx: watch::Sender<bool>,
    /// Bumped by [`AppState::reload_accounts_from_disk`] after the provider
    /// runtime is rebuilt. Long-lived loops that hold a provider (the IDLE
    /// watcher) subscribe and re-fetch the refreshed provider on each change,
    /// so a rotated credential takes effect without a daemon restart.
    reload_tx: watch::Sender<u64>,
    runtime_tasks: RuntimeTasks,
    draft_sync_notify: Arc<Notify>,
    provider_push_notify: Arc<Notify>,
    search_reindex_notify: Arc<Notify>,
    admin_blocking: Arc<Semaphore>,
    /// Held from snapshot to install by everything that rewrites the
    /// in-memory config, so one writer's stale snapshot can never replace
    /// another's change (a revoked cloud-data setting above all).
    pub(crate) config_write: tokio::sync::Mutex<()>,
    pub(crate) attachment_prefetch: tokio::sync::Mutex<()>,
    pub(crate) retitled_accounts: ParkingMutex<HashSet<AccountId>>,
    pub(crate) delivery_prefetch_backoff:
        ParkingMutex<HashMap<String, chrono::DateTime<chrono::Utc>>>,
    pub(crate) auth_sessions: ParkingMutex<HashMap<AuthSessionId, AuthSessionRuntime>>,
    /// Live progress of the sync pass running for each account, plus the
    /// contacts a mid-backfill account still owes the relationship worker.
    /// Both are per-run state that dies with the process, so neither belongs
    /// in the store.
    sync_runs: ParkingMutex<HashMap<AccountId, SyncRun>>,
    /// Accounts whose stored directions must be reconciled with their committed
    /// owned set after their next successful sync pass. An address change owes
    /// it, and so does startup, so a batch prepared with an older set, or a
    /// reclassify that failed, is repaired even after a restart. In memory: a
    /// restart owes every account again, which is the safe direction.
    direction_repair_owed: ParkingMutex<HashSet<AccountId>>,
    /// The id the next background-sync claim will take. A claim's cleanup
    /// must not clear a flag a *later* claim wrote, and the run entry a claim
    /// is stamped in is dropped the moment the account goes idle — so the
    /// counter that tells the two apart has to outlive the entry. Starts at
    /// 1, leaving 0 to mean "no claim".
    next_background_claim: std::sync::atomic::AtomicU64,
}

/// In-memory state of one account's sync run — a run being the whole backfill,
/// not the single provider page a pass covers.
#[derive(Default)]
struct SyncRun {
    /// Messages committed so far across this run's pages.
    synced: u32,
    /// Messages this run expects to commit in total, when the provider can
    /// say. Recomputed from each page's remaining count so a run that
    /// resumes part-way through a backfill still reports a denominator that
    /// matches its own `synced`.
    total: Option<u32>,
    message: String,
    /// Bumped on every reported milestone. The detached-sync reaper compares
    /// it across grace windows to tell a slow sync from a wedged one.
    revision: u64,
    /// Contacts whose relationship profile refresh was deferred because the
    /// account is mid-backfill; handed over in one batch when it finishes.
    deferred_relationship_contacts: BTreeSet<String>,
    /// Background syncs that have been acked but whose pass has not begun —
    /// they are queued behind the provider lock. The account counts as syncing
    /// while any are outstanding, otherwise another pass finishing in that
    /// window would report the account idle and a waiting client would stop
    /// short of the sync it actually asked for.
    background_syncs_queued: u32,
    /// Background passes between `begin` and `finalize`.
    background_syncs_running: u32,
    /// The last background-sync claim taken for this account. An earlier
    /// claim's cleanup compares against it before clearing the account's
    /// in-progress flag; `0` is "no claim has ever been taken", which is also
    /// what an entry recreated by unrelated progress carries.
    claim_generation: u64,
    /// A pass deferred the whole-table analytics repair because the backfill
    /// was still going. The debt is settled by the first pass that finds the
    /// backfill over — including one that synced nothing, which is how a
    /// provider signals the end of a backfill when its last page comes back
    /// empty.
    analytics_repair_owed: bool,
}

impl SyncRun {
    fn is_idle(&self) -> bool {
        self.revision == 0
            && self.deferred_relationship_contacts.is_empty()
            && self.background_syncs_queued == 0
            && self.background_syncs_running == 0
            && !self.analytics_repair_owed
    }
}

/// One client's claim on running a background sync for an account.
///
/// Held from the ack until the pass it started has been finalized, and
/// released on drop — so a panic inside the spawned task, or the runtime
/// dropping that task at shutdown, cannot leave an account permanently
/// "already syncing" with `sync_in_progress` stuck true.
pub(crate) struct BackgroundSyncClaim {
    state: Arc<AppState>,
    account_id: AccountId,
    /// Which claim this is, so its cleanup can tell "the flag I wrote" from
    /// "the flag the claim that replaced me wrote".
    generation: u64,
    started: bool,
    handed_off: bool,
}

impl BackgroundSyncClaim {
    /// The pass has taken the provider lock and written its own status row, so
    /// the claim stops standing in for it.
    pub(crate) fn mark_started(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let mut runs = self.state.sync_runs.lock();
        if let Some(run) = runs.get_mut(&self.account_id) {
            run.background_syncs_queued = run.background_syncs_queued.saturating_sub(1);
            run.background_syncs_running = run.background_syncs_running.saturating_add(1);
        }
    }

    /// The pass reached an owner that will finalize it — either it finished
    /// and was finalized inline, or it was detached and the reaper has it.
    /// Either way the status row is somebody's responsibility now, and this
    /// claim must not clear it on the way out.
    pub(crate) fn mark_handed_off(&mut self) {
        self.handed_off = true;
    }
}

impl Drop for BackgroundSyncClaim {
    fn drop(&mut self) {
        {
            let mut runs = self.state.sync_runs.lock();
            if let Some(run) = runs.get_mut(&self.account_id) {
                if self.started {
                    run.background_syncs_running = run.background_syncs_running.saturating_sub(1);
                } else {
                    run.background_syncs_queued = run.background_syncs_queued.saturating_sub(1);
                }
                if run.is_idle() && !self.handed_off {
                    runs.remove(&self.account_id);
                }
            }
        }
        if self.handed_off {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state = Arc::clone(&self.state);
        let account_id = self.account_id.clone();
        let generation = self.generation;
        handle.spawn(async move {
            state
                .clear_abandoned_background_sync(&account_id, generation)
                .await;
        });
    }
}

/// Background-worker DB concurrency cap. Held below the reader pool's
/// `max_connections` (see `core/store/src/pool.rs`) so at least
/// `reader_max - BACKGROUND_DB_PERMITS` connections always remain free
/// for interactive/status traffic even when every background worker is
/// busy. The semaphore is a construction-local shared across the three
/// background workers (semantic ingest, relationship analytics,
/// contacts refresh); each worker holds an `Arc` clone for its lifetime.
const BACKGROUND_DB_PERMITS: usize = 1;

pub(crate) struct AuthSessionRuntime {
    pub account: AccountConfigData,
    pub status: Arc<ParkingMutex<AuthSessionData>>,
    pub handle: JoinHandle<()>,
    pub code_grant: Option<AuthCodeGrant>,
    pub owner: Option<String>,
}

pub(crate) struct AuthCodeGrant {
    pub state: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub expires_at_unix: i64,
    pub used: bool,
    pub exchange: AuthCodeExchange,
}

pub(crate) struct AuthCodeExchangeRequest {
    pub code: String,
    pub redirect_uri: String,
    pub code_verifier: String,
}

pub(crate) type AuthCodeExchange = Arc<
    dyn Fn(
            AuthCodeExchangeRequest,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = std::result::Result<(), String>> + Send>,
        > + Send
        + Sync,
>;

/// Resolve the active locale at startup. Honors `MXR_LOCALE` first, falls
/// back to the config `general.locale` key, then to `"en"`. Trimmed +
/// lowercased so `EN`/` en `/`en` all resolve identically.
fn resolve_locale_code(config: &mxr_config::MxrConfig) -> String {
    std::env::var("MXR_LOCALE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| config.general.locale.clone())
}

impl AppState {
    pub fn is_restore_pending(&self) -> bool {
        self.restore_pending
            .load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn ensure_effects_allowed(&self) -> std::result::Result<(), String> {
        if self.is_restore_pending() {
            Err("Restored workspace is paused; inspect mxr recovery status and explicitly activate after stopping the source owner".into())
        } else {
            Ok(())
        }
    }
    pub async fn new() -> anyhow::Result<Self> {
        let mut config = mxr_config::load_config().unwrap_or_default();
        let data_dir = mxr_config::data_dir();
        std::fs::create_dir_all(&data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let dir_file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY)
                .open(&data_dir)?;
            dir_file.set_permissions(std::fs::Permissions::from_mode(0o700))?;
        }
        let daemon_lock = mxr_store::workspace_lease::acquire_daemon_lock(&data_dir)?;

        let db_path = data_dir.join("mxr.db");
        let index_path = data_dir.join("search_index");

        let store = Arc::new(Store::new(&db_path).await?);
        let context = crate::handler::assessments::context_key(
            config.messages.large_thread_recipients,
            mxr_store::asks_context_token().ok().as_deref(),
        );
        store.sync_assessment_context(&context).await?;
        store
            .sync_receiver_authority(&config.todo.trusted_authentication_services)
            .await?;
        std::fs::create_dir_all(&index_path)?;
        let pending = store.restore_pending().await?;
        if pending {
            config.llm.enabled = false;
            config.llm.overrides = Default::default();
            config.search.semantic.enabled = false;
            config.search.semantic.auto_download_models = false;
        }
        let activity = crate::activity::Recorder::spawn(store.clone(), &config.activity);
        let runtime_tasks = RuntimeTasks::default();
        let background_db = Arc::new(Semaphore::new(BACKGROUND_DB_PERMITS));
        let search_index = open_search_index(&index_path, &store).await?;
        let lexical_content_stale = std::sync::OnceLock::new();
        if let Some(path) = search_index.stale_content_path {
            let _ = lexical_content_stale.set(path);
        }
        let (search, search_worker) = SearchServiceHandle::start(search_index.index);
        runtime_tasks.set_search_worker(search_worker);
        let total_messages = store.count_all_messages().await.unwrap_or_default();
        let indexed_messages = search.num_docs().await.unwrap_or_default();
        if crate::reindex::startup_rebuild_needed(
            lexical_content_stale.get().is_some(),
            total_messages,
            indexed_messages,
        ) {
            search.hold_startup_rebuild();
        }
        let (semantic, semantic_worker) = SemanticServiceHandle::start(
            SemanticEngine::new(store.clone(), &data_dir, config.search.semantic.clone()),
            background_db.clone(),
            Arc::new(crate::power::read),
        );
        runtime_tasks.set_semantic_worker(semantic_worker);
        let llm = build_llm_runtime(&config.llm);
        let llm_state_path = (!mxr_config::is_demo_instance())
            .then(|| data_dir.join(crate::llm_background::STATE_FILE));
        if let Some(saved) = llm_state_path
            .as_deref()
            .and_then(crate::llm_background::load)
        {
            llm.restore_background_state(&saved);
        }
        let (relationship, relationship_worker) =
            RelationshipServiceHandle::start(store.clone(), llm.clone(), background_db.clone());
        runtime_tasks.set_relationship_worker(relationship_worker);
        let (contacts_refresh, contacts_refresh_worker) =
            ContactsRefreshHandle::start(store.clone(), background_db.clone());
        runtime_tasks.set_contacts_refresh_worker(contacts_refresh_worker);
        let account_addresses = Arc::new(mxr_core::types::InMemoryAccountAddressLookup::new());
        let sync_engine = Arc::new(SyncEngine::with_address_lookup(
            store.clone(),
            search.clone(),
            account_addresses.clone() as Arc<dyn mxr_core::types::AccountAddressLookup>,
        ));

        let provider_setup = Self::create_providers_from_config(&config, &store).await?;
        if let Err(err) = load_account_address_registry(&store, &account_addresses).await {
            tracing::warn!(error = %err, "failed initial account_addresses load");
        }
        account_addresses.mark_repair_owed();

        let direction_repair_owed: HashSet<AccountId> = match store.list_all_accounts().await {
            Ok(accounts) => accounts.into_iter().map(|account| account.id).collect(),
            Err(err) => {
                tracing::warn!(error = %err, "could not list accounts for direction repair");
                HashSet::new()
            }
        };
        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (shutdown_tx, _) = watch::channel(false);
        let (reload_tx, _) = watch::channel(0u64);
        let admin_blocking = Arc::new(Semaphore::new(2));

        let locale = mxr_core::i18n::select(&resolve_locale_code(&config));

        Ok(Self {
            _daemon_lock: Some(daemon_lock),
            remote_lifecycle: Default::default(),
            restore_pending: std::sync::atomic::AtomicBool::new(pending),
            #[cfg(test)]
            _test_attachment_dir: None,
            store,
            locale,
            activity,
            search,
            semantic,
            sorting_power_saving: ParkingMutex::new(None),
            relationship,
            contacts_refresh,
            llm,
            llm_state_path,
            sync_engine,
            account_addresses,
            rule_mutation_gate: Default::default(),
            treatment_previews: Default::default(),
            sweep_previews: Default::default(),
            purge_previews: Default::default(),
            selection_previews: Default::default(),
            category_rule_previews: Default::default(),
            category_previews: Default::default(),
            compose_proposals: Default::default(),
            sweep_gate: Default::default(),
            gist_queue: Default::default(),
            companion_apps: Default::default(),
            assistant: Default::default(),
            runtime: RwLock::new(ProviderRuntime {
                providers: provider_setup.providers,
                send_providers: provider_setup.send_providers,
                default_provider: provider_setup.default_provider,
                default_send_provider: provider_setup.default_send_provider,
            }),
            draft_operation_locks: ParkingMutex::new(HashMap::new()),
            todo_move_locks: ParkingMutex::new(HashMap::new()),
            attachment_materialization_locks: ParkingMutex::new(HashMap::new()),
            archive_runners: ParkingMutex::new(HashMap::new()),
            asks_llm_active: ParkingMutex::new(HashSet::new()),
            importance_watch_active: ParkingMutex::new(HashSet::new()),
            provider_operation_locks: ParkingMutex::new(HashMap::new()),
            search_reindex: TokioMutex::new(HashSet::new()),
            forget_drain: crate::message_deletion::ForgetDrainGate::default(),
            sync_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_notifies: ParkingMutex::new(HashMap::new()),
            event_tx,
            event_changes: Default::default(),
            sync_error_chimes: Default::default(),
            start_time: Instant::now(),
            wrapped_cache: ParkingMutex::new(HashMap::new()),
            wrapped_last_read: ParkingMutex::new(None),
            wrapped_generation: std::sync::atomic::AtomicU64::new(0),
            mode_cache: Default::default(),
            history_cache: Default::default(),
            reply_context_cache: ParkingMutex::new(HashMap::new()),
            analytics_startup_repair_done: std::sync::atomic::AtomicBool::new(false),
            lexical_search_warmed: std::sync::atomic::AtomicBool::new(false),
            lexical_content_stale,
            config: RwLock::new(config),
            assessment_config_gate: tokio::sync::RwLock::new(()),
            sender_facts_gate: tokio::sync::RwLock::new(()),
            shutdown_tx,
            reload_tx,
            runtime_tasks,
            draft_sync_notify: Arc::new(Notify::new()),
            provider_push_notify: Arc::new(Notify::new()),
            search_reindex_notify: Arc::new(Notify::new()),
            admin_blocking,
            config_write: Default::default(),
            attachment_prefetch: Default::default(),
            retitled_accounts: Default::default(),
            delivery_prefetch_backoff: ParkingMutex::new(HashMap::new()),
            auth_sessions: ParkingMutex::new(HashMap::new()),
            sync_runs: ParkingMutex::new(HashMap::new()),
            direction_repair_owed: ParkingMutex::new(direction_repair_owed),
            next_background_claim: std::sync::atomic::AtomicU64::new(1),
        })
    }

    /// Rebuild sync's registry from the store after an address change. Only
    /// sync direction reads the registry; sends and handler checks read the
    /// store, so a failed rebuild leaves them correct. The failure marks the
    /// registry stale, which sync reads as not loaded (direction Unknown) until
    /// `ensure_account_addresses_current` rebuilds it. Returns whether the
    /// rebuild succeeded.
    pub async fn refresh_account_addresses(&self) -> bool {
        match load_account_address_registry(&self.store, &self.account_addresses).await {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(error = %err, "failed to refresh account_addresses cache");
                false
            }
        }
    }

    /// Before a sync pass: retry a rebuild that failed earlier, then repair the
    /// directions written while it was stale. Returns false when the registry
    /// is still not loaded, in which case this pass writes Unknown.
    pub async fn ensure_account_addresses_current(&self) -> bool {
        if !self.account_addresses.is_loaded() && !self.refresh_account_addresses().await {
            return false;
        }
        self.repair_owed_directions().await;
        true
    }

    /// Reclassify the Unknown rows written while the registry was stale. Runs
    /// only when debt is owed, and keeps the debt if the reclassify fails.
    async fn repair_owed_directions(&self) {
        if !self.account_addresses.take_repair_owed() {
            return;
        }
        let lookup = self.account_addresses.clone();
        match self
            .store
            .reclassify_unknown_directions(|account_id, email| {
                lookup.is_account_address(account_id, email)
            })
            .await
        {
            Ok(repaired) => tracing::info!(
                directions = repaired,
                "reclassified directions written while the account address cache was stale"
            ),
            Err(err) => {
                self.account_addresses.mark_repair_owed();
                tracing::warn!(
                    error = %err,
                    "could not reclassify directions written while the account address cache was stale; retrying next pass"
                );
            }
        }
    }

    /// Every address the account answers to, read from committed store data.
    /// See `owned_addresses_for`.
    pub async fn owned_addresses(
        &self,
        account_id: &AccountId,
    ) -> std::result::Result<mxr_core::types::OwnedAddresses, sqlx::Error> {
        owned_addresses_for(&self.store, account_id).await
    }

    /// Load the lexical index structures used by an interactive search.
    /// Returns `true` when this call performed the warm-up and `false` when a
    /// previous call already did it for the current daemon process.
    pub async fn warm_lexical_search(&self, force: bool) -> Result<bool> {
        use std::sync::atomic::Ordering;

        if force {
            self.lexical_search_warmed.store(true, Ordering::Release);
        } else if self
            .lexical_search_warmed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(false);
        }

        if let Err(error) = self.search.warm().await {
            self.lexical_search_warmed.store(false, Ordering::Release);
            return Err(error);
        }

        self.lexical_search_warmed.store(true, Ordering::Release);
        Ok(true)
    }

    async fn create_providers_from_config(
        config: &mxr_config::MxrConfig,
        store: &Arc<Store>,
    ) -> anyhow::Result<ProviderSetup> {
        if store.restore_pending().await? {
            return Ok(ProviderSetup {
                providers: HashMap::new(),
                send_providers: HashMap::new(),
                default_provider: None,
                default_send_provider: None,
            });
        }
        let mut providers = HashMap::new();
        let mut send_providers = HashMap::new();
        let mut default_provider = None;
        let mut default_send_provider = None;
        let requested_default = config.general.default_account.as_deref();

        let mut keys: Vec<&String> = config.accounts.keys().collect();
        keys.sort();
        let reserved_tags: Vec<String> = config
            .accounts
            .values()
            .filter_map(|account| mxr_core::parse_account_tag(account.tag.as_deref()?).ok())
            .collect();
        for key in keys {
            let acct_config = &config.accounts[key];
            let provider_kind = sync_provider_kind(acct_config.sync.as_ref());
            let send_kind = send_provider_kind(acct_config.send.as_ref());
            let account_id = crate::handler::config_account_id(key, acct_config);

            let account = Account {
                id: account_id.clone(),
                name: acct_config.name.clone(),
                email: acct_config.email.clone(),
                sync_backend: provider_kind.map(|provider_kind| BackendRef {
                    provider_kind,
                    config_key: key.clone(),
                }),
                send_backend: send_kind.map(|provider_kind| BackendRef {
                    provider_kind,
                    config_key: key.clone(),
                }),
                enabled: acct_config.enabled,
            };
            store
                .insert_account_reserving(&account, &reserved_tags)
                .await?;

            if !acct_config.enabled {
                continue;
            }

            let sync_provider = match &acct_config.sync {
                Some(mxr_config::SyncProviderConfig::Gmail {
                    credential_source,
                    client_id,
                    client_secret,
                    token_ref,
                }) => {
                    let Some((cid, csecret)) = resolve_gmail_runtime_credentials(
                        *credential_source,
                        client_id,
                        client_secret.as_deref(),
                    ) else {
                        tracing::warn!(
                            account = %key,
                            "Gmail auth not ready, skipping provider: bundled OAuth credentials are unavailable"
                        );
                        continue;
                    };
                    let mut auth =
                        crate::provider_credentials::gmail_auth(cid, csecret, token_ref.clone());
                    match auth.load_existing().await {
                        Ok(()) => {
                            let client = mxr_provider_gmail::client::GmailClient::new(auth);
                            let provider = Arc::new(mxr_provider_gmail::GmailProvider::new(
                                account_id.clone(),
                                client,
                            ));
                            let sync_provider: Arc<dyn MailSyncProvider> = provider.clone();
                            if matches!(
                                acct_config.send,
                                Some(mxr_config::SendProviderConfig::Gmail)
                            ) {
                                let send_provider: Arc<dyn MailSendProvider> = provider.clone();
                                send_providers.insert(account_id.clone(), send_provider.clone());
                                if requested_default == Some(key.as_str())
                                    || default_send_provider.is_none()
                                {
                                    default_send_provider = Some(send_provider);
                                }
                            }
                            Some(sync_provider)
                        }
                        Err(e) => {
                            tracing::warn!(
                                account = %key,
                                "Gmail auth not ready, skipping provider: {e}"
                            );
                            None
                        }
                    }
                }
                Some(mxr_config::SyncProviderConfig::Imap {
                    host,
                    port,
                    username,
                    password_ref,
                    auth_required,
                    use_tls,
                    tls_mode,
                    max_connections,
                    tls_cert_sha256,
                    archive_folder,
                    trash_folder,
                }) => {
                    match crate::provider_credentials::imap_config_with_credentials(
                        host.clone(),
                        *port,
                        username.clone(),
                        password_ref.clone(),
                        *auth_required,
                        *use_tls,
                        tls_mode.map(crate::provider_credentials::config_tls_mode_to_imap),
                        *max_connections,
                    )
                    .and_then(|config| {
                        Ok(config
                            .with_tls_cert_sha256(tls_cert_sha256.clone())?
                            .with_archive_folder(archive_folder.clone())
                            .with_trash_folder(trash_folder.clone()))
                    }) {
                        Ok(config) => Some(Arc::new(mxr_provider_imap::ImapProvider::new(
                            account_id.clone(),
                            config,
                        )) as Arc<dyn MailSyncProvider>),
                        Err(error) => {
                            tracing::warn!(
                                account = %key,
                                "IMAP provider config invalid, skipping account: {error}"
                            );
                            None
                        }
                    }
                }
                Some(mxr_config::SyncProviderConfig::OutlookPersonal {
                    client_id,
                    token_ref,
                }) => build_outlook_sync_provider(
                    client_id,
                    token_ref,
                    mxr_provider_outlook::OutlookTenant::Personal,
                    &account_id,
                    &acct_config.email,
                    key,
                )?,
                Some(mxr_config::SyncProviderConfig::OutlookWork {
                    client_id,
                    token_ref,
                }) => build_outlook_sync_provider(
                    client_id,
                    token_ref,
                    mxr_provider_outlook::OutlookTenant::Work,
                    &account_id,
                    &acct_config.email,
                    key,
                )?,
                Some(mxr_config::SyncProviderConfig::Jmap {
                    session_url,
                    username,
                    password_ref,
                    bearer_token_ref,
                    auth_required,
                }) => {
                    match crate::provider_credentials::jmap_config_with_credentials(
                        session_url.clone(),
                        username.clone(),
                        password_ref.clone(),
                        bearer_token_ref.clone(),
                        *auth_required,
                    )
                    .and_then(|jmap_cfg| {
                        mxr_provider_jmap::JmapProvider::new(account_id.clone(), jmap_cfg)
                            .map_err(|error| error.to_string())
                    }) {
                        Ok(provider) => {
                            let provider = Arc::new(provider);
                            if matches!(
                                acct_config.send,
                                Some(mxr_config::SendProviderConfig::Jmap)
                            ) {
                                let send_provider: Arc<dyn MailSendProvider> = provider.clone();
                                send_providers.insert(account_id.clone(), send_provider.clone());
                                if requested_default == Some(key.as_str())
                                    || default_send_provider.is_none()
                                {
                                    default_send_provider = Some(send_provider);
                                }
                            }
                            Some(provider as Arc<dyn MailSyncProvider>)
                        }
                        Err(error) => {
                            tracing::warn!(
                                account = %key,
                                "JMAP provider config invalid, skipping account: {error}"
                            );
                            None
                        }
                    }
                }
                Some(mxr_config::SyncProviderConfig::Pop3 {
                    host,
                    port,
                    username,
                    password_ref,
                    auth_required,
                    use_tls,
                    tls_mode,
                    tls_cert_sha256,
                    leave_on_server,
                }) => {
                    match crate::provider_credentials::pop3_config_with_credentials(
                        host.clone(),
                        *port,
                        username.clone(),
                        password_ref.clone(),
                        *auth_required,
                        *use_tls,
                        tls_mode.map(crate::provider_credentials::config_tls_mode_to_pop3),
                        tls_cert_sha256.clone(),
                        *leave_on_server,
                    ) {
                        Ok(pop3_cfg) => {
                            let mut provider =
                                mxr_provider_pop3::Pop3Provider::new(account_id.clone(), pop3_cfg);
                            if config.general.auto_download_attachments {
                                provider = provider.with_delete_hold(Arc::new(
                                    crate::attachment_downloads::KeepUntilDownloaded::new(
                                        Arc::clone(store),
                                        account_id.clone(),
                                    ),
                                ));
                            }
                            Some(Arc::new(provider) as Arc<dyn MailSyncProvider>)
                        }
                        Err(error) => {
                            tracing::warn!(
                                account = %key,
                                "POP3 provider config invalid, skipping account: {error}"
                            );
                            None
                        }
                    }
                }
                Some(mxr_config::SyncProviderConfig::Fake) => {
                    let fake = Arc::new(mxr_provider_fake::FakeProvider::new_with_updates_cuts(
                        account_id.clone(),
                        &crate::handler::updates::cuts_from(&config.updates.cuts).labels(),
                    ));
                    if matches!(acct_config.send, Some(mxr_config::SendProviderConfig::Fake)) {
                        let send_provider: Arc<dyn MailSendProvider> = fake.clone();
                        send_providers.insert(account_id.clone(), send_provider.clone());
                        if requested_default == Some(key.as_str())
                            || default_send_provider.is_none()
                        {
                            default_send_provider = Some(send_provider);
                        }
                    }
                    Some(fake as Arc<dyn MailSyncProvider>)
                }
                None => None,
            };

            if let Some(sync_provider) = sync_provider {
                if requested_default == Some(key.as_str()) || default_provider.is_none() {
                    default_provider = Some(sync_provider.clone());
                }
                providers.insert(account_id.clone(), sync_provider);
            }

            if matches!(
                acct_config.send,
                Some(mxr_config::SendProviderConfig::Gmail)
            ) && !send_providers.contains_key(&account_id)
            {
                if providers.contains_key(&account_id) {
                    anyhow::bail!("Account '{key}' uses gmail send without gmail sync");
                }
                tracing::warn!(
                    account = %key,
                    "Skipping Gmail send provider: sync provider not available"
                );
            }

            if matches!(acct_config.send, Some(mxr_config::SendProviderConfig::Jmap))
                && !send_providers.contains_key(&account_id)
            {
                if providers.contains_key(&account_id) {
                    anyhow::bail!("Account '{key}' uses jmap send without jmap sync");
                }
                tracing::warn!(
                    account = %key,
                    "Skipping JMAP send provider: sync provider not available"
                );
            }

            if let Some(mxr_config::SendProviderConfig::Smtp {
                host,
                port,
                username,
                password_ref,
                auth_required,
                use_tls,
                tls_mode,
                tls_cert_sha256,
            }) = &acct_config.send
            {
                match crate::provider_credentials::smtp_config_with_credentials(
                    host.clone(),
                    *port,
                    username.clone(),
                    password_ref.clone(),
                    *auth_required,
                    *use_tls,
                    tls_mode.map(crate::provider_credentials::config_tls_mode_to_smtp),
                    tls_cert_sha256.clone(),
                ) {
                    Ok(config) => {
                        let send_provider =
                            Arc::new(mxr_provider_smtp::SmtpSendProvider::new(config))
                                as Arc<dyn MailSendProvider>;
                        if requested_default == Some(key.as_str())
                            || default_send_provider.is_none()
                        {
                            default_send_provider = Some(send_provider.clone());
                        }
                        send_providers.insert(account_id.clone(), send_provider);
                    }
                    Err(error) => {
                        tracing::warn!(
                            account = %key,
                            "SMTP send provider config invalid, skipping account send: {error}"
                        );
                    }
                }
            }

            if let Some(
                mxr_config::SendProviderConfig::OutlookPersonal { token_ref, .. }
                | mxr_config::SendProviderConfig::OutlookWork { token_ref, .. },
            ) = &acct_config.send
            {
                let tenant = match &acct_config.send {
                    Some(mxr_config::SendProviderConfig::OutlookWork { .. }) => {
                        mxr_provider_outlook::OutlookTenant::Work
                    }
                    _ => mxr_provider_outlook::OutlookTenant::Personal,
                };
                let cid = match &acct_config.sync {
                    Some(
                        mxr_config::SyncProviderConfig::OutlookPersonal {
                            client_id: Some(id),
                            ..
                        }
                        | mxr_config::SyncProviderConfig::OutlookWork {
                            client_id: Some(id),
                            ..
                        },
                    ) => Some(id.clone()),
                    _ => None,
                }
                .or_else(|| match &acct_config.send {
                    Some(
                        mxr_config::SendProviderConfig::OutlookPersonal {
                            client_id: Some(id),
                            ..
                        }
                        | mxr_config::SendProviderConfig::OutlookWork {
                            client_id: Some(id),
                            ..
                        },
                    ) => Some(id.clone()),
                    _ => None,
                })
                .or_else(|| mxr_provider_outlook::BUNDLED_CLIENT_ID.map(String::from))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Outlook send for '{key}' has no client_id and no bundled OUTLOOK_CLIENT_ID"
                    )
                })?;
                let auth = std::sync::Arc::new(crate::provider_credentials::outlook_auth(
                    cid,
                    token_ref.clone(),
                    tenant,
                ));
                let token_fn: std::sync::Arc<
                    dyn Fn() -> futures::future::BoxFuture<'static, anyhow::Result<String>>
                        + Send
                        + Sync,
                > = std::sync::Arc::new(move || {
                    let auth = auth.clone();
                    Box::pin(async move {
                        auth.get_valid_access_token()
                            .await
                            .map_err(|e| anyhow::anyhow!(e))
                    })
                });
                let smtp_host = match tenant {
                    mxr_provider_outlook::OutlookTenant::Personal => "smtp-mail.outlook.com",
                    mxr_provider_outlook::OutlookTenant::Work => "smtp.office365.com",
                };
                let send_provider = Arc::new(mxr_provider_outlook::OutlookSmtpSendProvider::new(
                    smtp_host.to_string(),
                    587,
                    acct_config.email.clone(),
                    token_fn,
                )) as Arc<dyn MailSendProvider>;
                if requested_default == Some(key.as_str()) || default_send_provider.is_none() {
                    default_send_provider = Some(send_provider.clone());
                }
                send_providers.insert(account_id.clone(), send_provider);
            }

            if matches!(acct_config.send, Some(mxr_config::SendProviderConfig::Fake))
                && !send_providers.contains_key(&account_id)
            {
                let fake = Arc::new(mxr_provider_fake::FakeProvider::new(account_id.clone()))
                    as Arc<dyn MailSendProvider>;
                if requested_default == Some(key.as_str()) || default_send_provider.is_none() {
                    default_send_provider = Some(fake.clone());
                }
                send_providers.insert(account_id.clone(), fake);
            }
        }

        match crate::account_identity::resolve_from_store(store, config).await {
            Ok(resolution) => crate::account_identity::log_warnings(&resolution.warnings),
            Err(error) => tracing::error!(%error, "could not resolve account colours and tags"),
        }

        Ok(ProviderSetup {
            providers,
            send_providers,
            default_provider,
            default_send_provider,
        })
    }

    pub fn data_dir() -> std::path::PathBuf {
        mxr_config::data_dir()
    }

    pub fn uptime_secs(&self) -> u64 {
        self.start_time.elapsed().as_secs()
    }

    /// Look up a cached `Wrapped` summary if one was computed within
    /// `WRAPPED_CACHE_TTL`. Returns `None` on miss or expiry; expired
    /// entries are evicted lazily on the next miss for that key.
    pub(crate) fn wrapped_cache_get(
        &self,
        key: &WrappedCacheKey,
    ) -> Option<Arc<types::WrappedSummary>> {
        let mut cache = self.wrapped_cache.lock();
        if let Some((stored_at, summary)) = cache.get(key) {
            if stored_at.elapsed() < WRAPPED_CACHE_TTL {
                return Some(summary.clone());
            }
            cache.remove(key);
        }
        None
    }

    /// Drop every cached `Wrapped` summary. A direction change moves the counts
    /// they were computed from, so they must not be served until they expire.
    pub(crate) fn wrapped_cache_clear(&self) {
        let mut cache = self.wrapped_cache.lock();
        cache.clear();
        self.wrapped_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The generation a summary must be computed under to be cached.
    pub(crate) fn wrapped_cache_generation(&self) -> u64 {
        self.wrapped_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Insert a `Wrapped` summary computed under `generation` (read with
    /// `wrapped_cache_generation` before the store query). A summary from an
    /// older generation describes mail a clear has since changed, so it is
    /// dropped rather than cached.
    pub(crate) fn note_wrapped_read(&self) {
        *self.wrapped_last_read.lock() = Some(Instant::now());
    }

    pub(crate) fn wrapped_cache_has_entries(&self) -> bool {
        let recently_read = self
            .wrapped_last_read
            .lock()
            .is_some_and(|at| at.elapsed() < WRAPPED_CACHE_TTL);
        if !recently_read {
            self.wrapped_cache.lock().clear();
            return false;
        }
        let mut cache = self.wrapped_cache.lock();
        cache.retain(|_, (stored_at, _)| stored_at.elapsed() < WRAPPED_CACHE_TTL);
        !cache.is_empty()
    }

    pub(crate) fn clear_account_caches(&self, account_id: &AccountId) {
        self.history_cache.remove_account(account_id);
        self.wrapped_cache_clear();
        self.mode_cache.clear();
        self.reply_context_cache.lock().clear();
        self.provider_operation_locks
            .lock()
            .retain(|k, lock| k != account_id || Arc::strong_count(lock) > 1);
        self.idle_notifies
            .lock()
            .retain(|k, notify| k != account_id || Arc::strong_count(notify) > 1);
    }

    pub(crate) fn register_background_task(&self, name: &str, handle: JoinHandle<()>) {
        self.runtime_tasks.push_extra_task(name, handle);
    }

    pub(crate) fn wrapped_cache_put(
        &self,
        key: WrappedCacheKey,
        summary: Arc<types::WrappedSummary>,
        generation: u64,
    ) {
        const MAX_WRAPPED_CACHE: usize = 16;
        let mut cache = self.wrapped_cache.lock();
        if generation != self.wrapped_cache_generation() {
            return;
        }
        cache.retain(|_, (stored_at, _)| stored_at.elapsed() < WRAPPED_CACHE_TTL);
        while cache.len() >= MAX_WRAPPED_CACHE && !cache.contains_key(&key) {
            let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, (stored_at, _))| *stored_at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            cache.remove(&oldest);
        }
        cache.insert(key, (Instant::now(), summary));
    }

    /// Serve the cached `Wrapped` summary `checked` for another full TTL, its
    /// window now ending at `window_end`. Only for a summary whose mail has not
    /// changed since it was computed. Returns false when `checked` is no longer
    /// the live entry for `key`.
    pub(crate) fn wrapped_cache_renew(
        &self,
        key: &WrappedCacheKey,
        checked: &Arc<types::WrappedSummary>,
        window_end: chrono::DateTime<chrono::Utc>,
    ) -> bool {
        let mut cache = self.wrapped_cache.lock();
        match cache.get_mut(key) {
            Some((stored_at, summary))
                if Arc::ptr_eq(summary, checked) && stored_at.elapsed() < WRAPPED_CACHE_TTL =>
            {
                let mut renewed = (**summary).clone();
                renewed.window_end = window_end;
                *summary = Arc::new(renewed);
                *stored_at = Instant::now();
                true
            }
            _ => false,
        }
    }

    pub fn config_snapshot(&self) -> mxr_config::MxrConfig {
        self.config.read().clone()
    }

    /// The snooze hours the time parser needs, without cloning the config;
    /// `ResolveTime` runs on every debounced keystroke in the web app.
    pub fn snooze_time_prefs(&self) -> mxr_core::natural_time::TimePrefs {
        self.config.read().snooze.time_prefs()
    }

    pub fn attachment_dir(&self) -> std::path::PathBuf {
        self.config_snapshot().general.attachment_dir
    }

    pub fn hook_timeout_secs(&self) -> u64 {
        self.config_snapshot().general.hook_timeout
    }

    pub fn sync_interval_secs(&self) -> u64 {
        self.config_snapshot().general.sync_interval
    }

    pub async fn acquire_draft_operation(
        &self,
        draft_id: &mxr_core::DraftId,
    ) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.draft_operation_locks.lock();
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            locks
                .entry(draft_id.clone())
                .or_insert_with(|| Arc::new(TokioMutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }

    /// Serialises moves of one email to Todos. Entries nobody holds or waits on
    /// are dropped on the way in, so the map does not grow with every email.
    pub async fn acquire_todo_move(&self, message_id: &mxr_core::MessageId) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.todo_move_locks.lock();
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            locks
                .entry(message_id.clone())
                .or_insert_with(|| Arc::new(TokioMutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }

    pub async fn acquire_provider_operation(&self, account_id: &AccountId) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.provider_operation_locks.lock();
            locks
                .entry(account_id.clone())
                .or_insert_with(|| Arc::new(TokioMutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }

    pub(crate) fn try_acquire_provider_operation(
        &self,
        account_id: &AccountId,
    ) -> Option<OwnedMutexGuard<()>> {
        self.provider_operation_locks
            .lock()
            .entry(account_id.clone())
            .or_insert_with(|| Arc::new(TokioMutex::new(())))
            .clone()
            .try_lock_owned()
            .ok()
    }

    pub(crate) async fn acquire_attachment_materialization(
        &self,
        message_id: &mxr_core::MessageId,
        attachment_id: &mxr_core::AttachmentId,
    ) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.attachment_materialization_locks.lock();
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            locks
                .entry((message_id.clone(), attachment_id.clone()))
                .or_insert_with(|| Arc::new(TokioMutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }

    /// Record a sync milestone for `account_id`, adding `synced` to the run's
    /// running total. Creates the run entry if this is its first milestone.
    pub(crate) fn record_sync_progress(
        &self,
        account_id: &AccountId,
        synced: u32,
        message: String,
    ) {
        let mut runs = self.sync_runs.lock();
        let run = runs.entry(account_id.clone()).or_default();
        run.synced = run.synced.saturating_add(synced);
        run.message = message;
        run.revision = run.revision.wrapping_add(1);
    }

    /// Record how many messages the pass still has to deliver, counting the
    /// page it just fetched. Turned into the run's denominator by adding what
    /// the run has already committed.
    ///
    /// A steady-state poll reports nothing left and has committed nothing, and
    /// "0 of 0" is not progress — it is an idle account, and every client would
    /// render it as one more thing happening. A run that has already stored
    /// something keeps its denominator when a final page reports nothing left:
    /// that is a genuine "16,500 of 16,500".
    pub(crate) fn record_sync_remaining(&self, account_id: &AccountId, remaining: u32) {
        let mut runs = self.sync_runs.lock();
        let run = runs.entry(account_id.clone()).or_default();
        if remaining == 0 && run.synced == 0 {
            return;
        }
        run.total = Some(run.synced.saturating_add(remaining));
    }

    /// Void the message count reported for the current pass. The sync engine
    /// restarts a pass from an empty cursor when it has to rebuild label
    /// associations; without this the page it already reported is counted
    /// twice.
    pub(crate) fn reset_sync_progress(&self, account_id: &AccountId) {
        let mut runs = self.sync_runs.lock();
        if let Some(run) = runs.get_mut(account_id) {
            run.synced = 0;
            run.total = None;
        }
    }

    /// Progress to report for `account_id`, or `None` when no pass has
    /// reported anything since the last run finished.
    pub(crate) fn sync_progress(&self, account_id: &AccountId) -> Option<SyncProgressData> {
        let runs = self.sync_runs.lock();
        let run = runs.get(account_id)?;
        (run.revision > 0).then(|| SyncProgressData {
            current: run.synced,
            total: run.total,
            message: run.message.clone(),
        })
    }

    /// Milestone counter for `account_id`. Two equal readings taken a grace
    /// period apart mean the sync reported nothing in between.
    pub(crate) fn sync_progress_revision(&self, account_id: &AccountId) -> u64 {
        self.sync_runs
            .lock()
            .get(account_id)
            .map_or(0, |run| run.revision)
    }

    /// Drop the run's progress once the backfill it was tracking is over.
    /// A `has_more` page is not the end of a backfill, so the totals are kept
    /// and the next page carries on counting from them.
    pub(crate) fn finish_sync_run(&self, account_id: &AccountId, has_more: bool) {
        if has_more {
            return;
        }
        let mut runs = self.sync_runs.lock();
        let Some(run) = runs.get_mut(account_id) else {
            return;
        };
        run.synced = 0;
        run.total = None;
        run.message.clear();
        run.revision = 0;
        if run.is_idle() {
            runs.remove(account_id);
        }
    }

    /// Note that a pass deferred the whole-table analytics repair.
    /// Mark an account for a direction reconciliation after its next successful
    /// sync pass.
    pub(crate) fn owe_direction_repair(&self, account_id: &AccountId) {
        self.direction_repair_owed.lock().insert(account_id.clone());
    }

    pub(crate) fn take_direction_repair(&self, account_id: &AccountId) -> bool {
        self.direction_repair_owed.lock().remove(account_id)
    }

    pub(crate) fn owe_analytics_repair(&self, account_id: &AccountId) {
        self.sync_runs
            .lock()
            .entry(account_id.clone())
            .or_default()
            .analytics_repair_owed = true;
    }

    pub(crate) fn take_analytics_repair_debt(&self, account_id: &AccountId) -> bool {
        let mut runs = self.sync_runs.lock();
        let Some(run) = runs.get_mut(account_id) else {
            return false;
        };
        let owed = std::mem::take(&mut run.analytics_repair_owed);
        if run.is_idle() {
            runs.remove(account_id);
        }
        owed
    }

    /// Add contacts the relationship worker should refresh once the account's
    /// backfill finishes.
    pub(crate) fn defer_relationship_contacts(
        &self,
        account_id: &AccountId,
        contacts: impl IntoIterator<Item = String>,
    ) {
        let mut runs = self.sync_runs.lock();
        runs.entry(account_id.clone())
            .or_default()
            .deferred_relationship_contacts
            .extend(contacts);
    }

    pub(crate) fn take_deferred_relationship_contacts(
        &self,
        account_id: &AccountId,
    ) -> BTreeSet<String> {
        let mut runs = self.sync_runs.lock();
        let Some(run) = runs.get_mut(account_id) else {
            return BTreeSet::new();
        };
        let taken = std::mem::take(&mut run.deferred_relationship_contacts);
        if run.is_idle() {
            runs.remove(account_id);
        }
        taken
    }

    pub(crate) fn has_deferred_relationship_contacts(&self, account_id: &AccountId) -> bool {
        self.sync_runs
            .lock()
            .get(account_id)
            .is_some_and(|run| !run.deferred_relationship_contacts.is_empty())
    }

    /// Claim the right to run a background sync for `account_id`, or `None`
    /// when one is already claimed — the caller then acks without starting a
    /// second pass behind the same provider lock.
    pub(crate) fn claim_background_sync(
        state: &Arc<Self>,
        account_id: &AccountId,
    ) -> Option<BackgroundSyncClaim> {
        let generation = {
            let mut runs = state.sync_runs.lock();
            let run = runs.entry(account_id.clone()).or_default();
            if run.background_syncs_queued > 0 || run.background_syncs_running > 0 {
                return None;
            }
            run.background_syncs_queued = 1;
            run.claim_generation = state
                .next_background_claim
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            run.claim_generation
        };
        Some(BackgroundSyncClaim {
            state: Arc::clone(state),
            account_id: account_id.clone(),
            generation,
            started: false,
            handed_off: false,
        })
    }

    /// Whether a background-sync claim *later* than `generation` now owns
    /// `account_id`.
    ///
    /// Deliberately an ordering test rather than an equality one: the run
    /// entry is dropped when the account goes idle and recreated by the next
    /// thing that reports progress, and such an entry carries generation `0`.
    /// Only a claim that came after `generation` owns the account's
    /// in-progress flag; anything else leaves the earlier claim responsible
    /// for the flag it wrote.
    fn background_claim_superseded(&self, account_id: &AccountId, generation: u64) -> bool {
        self.sync_runs
            .lock()
            .get(account_id)
            .is_some_and(|run| run.claim_generation > generation)
    }

    /// Clear the `sync_in_progress` a background-sync claim left behind when
    /// nothing finalized its pass — unless a later claim has taken the
    /// account over.
    ///
    /// The window this guards is short but real: the claim releases the
    /// account synchronously and only then spawns this, so a client can be
    /// acked and write its own `sync_in_progress = true` in between. Clearing
    /// it then leaves that client polling a row that says idle for a sync
    /// that is about to run.
    pub(crate) async fn clear_abandoned_background_sync(
        &self,
        account_id: &AccountId,
        generation: u64,
    ) {
        if self.background_claim_superseded(account_id, generation) {
            return;
        }
        tracing::warn!(account = %account_id, "background sync ended without finalizing; clearing its in-progress flag");
        self.write_sync_in_progress(account_id, false).await;
        self.restore_busy_if_superseded(account_id, generation)
            .await;
    }

    /// Mark the account busy again if a claim later than `generation` took it
    /// over while the clearing write was in flight *and is still holding it*.
    ///
    /// That claim wrote its own `true` before our `false` landed, so without
    /// this the row ends up idle for a sync that is about to run. The later
    /// writer has to win with "busy" — the same rule, and the same repair, as
    /// the sync finalizer's `reassert_busy_if_background_sync_queued`.
    ///
    /// Liveness is what this asks and the skip-the-clear check does not, and
    /// the asymmetry is the point. Merely *existing* is enough for a later
    /// claim to own the row, so an earlier cleanup must not clear it. Writing
    /// `true` is the stronger act: a later claim that has already finished
    /// left its own verdict in that row, and re-asserting busy over it would
    /// strand an idle account as syncing until the next daemon start — the
    /// direction the ordering test exists to rule out.
    async fn restore_busy_if_superseded(&self, account_id: &AccountId, generation: u64) {
        let superseded_by_a_live_claim = {
            let runs = self.sync_runs.lock();
            runs.get(account_id).is_some_and(|run| {
                run.claim_generation > generation
                    && (run.background_syncs_queued > 0 || run.background_syncs_running > 0)
            })
        };
        if superseded_by_a_live_claim {
            self.write_sync_in_progress(account_id, true).await;
        }
    }

    /// Set `account_id`'s in-progress flag. A store error is dropped rather
    /// than returned: this runs in a task spawned from a `Drop` with nobody
    /// left to hand it to, and a row that keeps the wrong value is reconciled
    /// at the next daemon start (`reconcile_interrupted_syncs`).
    async fn write_sync_in_progress(&self, account_id: &AccountId, in_progress: bool) {
        let _ = self
            .store
            .upsert_sync_runtime_status(
                account_id,
                &mxr_store::SyncRuntimeStatusUpdate {
                    sync_in_progress: Some(in_progress),
                    ..Default::default()
                },
            )
            .await;
    }

    /// Whether a background sync has been acked for `account_id` but has not
    /// yet begun its pass. A pass finishing in that window must not report the
    /// account idle: the queued sync is the one the client is waiting for.
    pub(crate) fn background_sync_queued(&self, account_id: &AccountId) -> bool {
        self.sync_runs
            .lock()
            .get(account_id)
            .is_some_and(|run| run.background_syncs_queued > 0)
    }

    /// Whether a background sync for `account_id` is queued or running. The
    /// claim exists before the stored row says so.
    pub(crate) fn background_sync_claimed(&self, account_id: &AccountId) -> bool {
        self.sync_runs
            .lock()
            .get(account_id)
            .is_some_and(|run| run.background_syncs_queued > 0 || run.background_syncs_running > 0)
    }

    pub fn shutdown_receiver(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Subscribe to the provider-reload signal. The value is an opaque
    /// generation counter; a change means the provider runtime was rebuilt and
    /// any long-lived provider handle should be re-fetched.
    pub fn reload_receiver(&self) -> watch::Receiver<u64> {
        self.reload_tx.subscribe()
    }

    /// Signal that the provider runtime was rebuilt so long-lived loops (the
    /// IDLE watcher) drop their captured provider and re-fetch the fresh one.
    pub fn signal_providers_reloaded(&self) {
        self.reload_tx
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub fn shutdown_requested(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    pub(crate) fn publish_event(
        &self,
        source: mxr_protocol::ClientKind,
        event: mxr_protocol::DaemonEvent,
    ) -> u64 {
        let boot_id = self.remote_lifecycle.boot_id();
        self.event_changes
            .record_and_broadcast(boot_id, event, |_seq, event| {
                let _ = self.event_tx.send(mxr_protocol::IpcMessage {
                    expected_workspace: None,
                    id: 0,
                    source,
                    payload: mxr_protocol::IpcPayload::Event(event),
                });
            })
    }

    pub(crate) fn begin_remote_drain(&self, deadline_seconds: u32) {
        let now = chrono::Utc::now().timestamp();
        let seconds = deadline_seconds.clamp(1, 30);
        if self.remote_lifecycle.drain(now, seconds) {
            self.publish_event(
                mxr_protocol::ClientKind::Daemon,
                mxr_protocol::DaemonEvent::ServerStopping {
                    boot_id: self.remote_lifecycle.boot_id().into(),
                    deadline_at: now + i64::from(seconds),
                },
            );
        }
    }
    pub fn request_shutdown(&self) {
        self.begin_remote_drain(5);
        self.shutdown_tx.send_replace(true);
    }

    pub fn register_sync_loop_handle(&self, account_id: AccountId, handle: JoinHandle<()>) {
        self.runtime_tasks.register_sync_loop(account_id, handle);
    }

    pub fn register_idle_loop_handle(&self, account_id: AccountId, handle: JoinHandle<()>) {
        self.runtime_tasks.register_idle_loop(account_id, handle);
    }

    pub fn finish_sync_loop(&self, account_id: &AccountId) {
        self.sync_loop_accounts.lock().remove(account_id);
        self.runtime_tasks.finish_sync_loop(account_id);
    }

    /// Phase 3.1: returns the per-account `Notify` the IDLE watcher
    /// signals to wake the sync loop. Created on first request; the
    /// same handle is shared between watcher and sync loop.
    pub fn idle_notify_for_account(&self, account_id: &AccountId) -> Arc<Notify> {
        let mut guard = self.idle_notifies.lock();
        guard
            .entry(account_id.clone())
            .or_insert_with(|| Arc::new(Notify::new()))
            .clone()
    }

    /// Phase 3.1: try to claim the right to spawn an IDLE watcher loop
    /// for `account_id`. Returns true on first call per account so the
    /// caller knows it's safe to `tokio::spawn`. Subsequent calls
    /// return false and the caller skips. Mirrors
    /// `mark_sync_loop_spawned`.
    pub fn mark_idle_loop_spawned(&self, account_id: &AccountId) -> bool {
        self.idle_loop_accounts.lock().insert(account_id.clone())
    }

    pub fn finish_idle_loop(&self, account_id: &AccountId) {
        self.idle_loop_accounts.lock().remove(account_id);
        self.runtime_tasks.finish_idle_loop(account_id);
    }

    pub fn register_reply_pair_reconciler(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_reply_pair_reconciler(handle);
    }

    pub fn register_contacts_refresher(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_contacts_refresher(handle);
    }

    pub fn register_wrapped_warmer(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_wrapped_warmer(handle);
    }

    pub fn register_snooze_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_snooze_loop(handle);
    }

    pub fn register_auto_reminders_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_auto_reminders_loop(handle);
    }

    pub fn register_todo_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_todo_loop(handle);
    }

    pub fn register_microsoft_todo_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_microsoft_todo_loop(handle);
    }

    pub fn register_records_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_records_loop(handle);
    }

    pub fn register_scheduled_sends_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_scheduled_sends_loop(handle);
    }

    pub fn register_draft_sync_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_draft_sync_loop(handle);
    }

    pub fn draft_sync_notify(&self) -> Arc<Notify> {
        self.draft_sync_notify.clone()
    }

    pub fn notify_draft_sync(&self) {
        self.draft_sync_notify.notify_one();
    }

    pub(crate) fn provider_push_notify(&self) -> Arc<Notify> {
        self.provider_push_notify.clone()
    }

    pub(crate) fn search_reindex_notify(&self) -> Arc<Notify> {
        self.search_reindex_notify.clone()
    }

    pub(crate) fn notify_mail_changed_here(&self) {
        self.provider_push_notify.notify_one();
        self.search_reindex_notify.notify_one();
    }

    pub fn register_startup_maintenance(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_startup_maintenance(handle);
    }

    pub fn register_bridge_loop(&self, handle: JoinHandle<()>) {
        self.runtime_tasks.set_bridge_loop(handle);
    }

    pub async fn shutdown_runtime_tasks(&self, timeout: Duration) {
        let drain_started = Instant::now();
        let deadline = tokio::time::Instant::now() + timeout;
        self.request_shutdown();

        let (search, semantic, relationship, contacts_refresh) = tokio::join!(
            tokio::time::timeout_at(deadline, self.search.request_shutdown()),
            tokio::time::timeout_at(deadline, self.semantic.request_shutdown()),
            tokio::time::timeout_at(deadline, self.relationship.request_shutdown()),
            tokio::time::timeout_at(deadline, self.contacts_refresh.request_shutdown()),
        );
        log_service_shutdown_result("search", search);
        log_service_shutdown_result("semantic", semantic);
        log_service_shutdown_result("relationship", relationship);
        log_service_shutdown_result("contacts refresh", contacts_refresh);

        for mut task in self.runtime_tasks.take_all() {
            let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now())
            else {
                if !task.handle.is_finished() {
                    task.handle.abort();
                    tracing::warn!(task = %task.name, "runtime task drain timed out");
                }
                continue;
            };

            match tokio::time::timeout(remaining, &mut task.handle).await {
                Ok(Ok(())) => tracing::trace!(task = %task.name, "runtime task stopped"),
                Ok(Err(error)) => {
                    tracing::warn!(task = %task.name, "runtime task join failed: {error}");
                }
                Err(_) => {
                    if !task.handle.is_finished() {
                        task.handle.abort();
                        tracing::warn!(task = %task.name, "runtime task drain timed out");
                    }
                }
            }
        }

        for (session_id, session) in self.auth_sessions.lock().drain() {
            session.handle.abort();
            tracing::trace!(session_id = %session_id.0, "auth session task aborted");
        }

        crate::llm_background::save_if_changed(self).await;

        tracing::info!(
            elapsed_ms = drain_started.elapsed().as_secs_f64() * 1000.0,
            "daemon shutdown drain completed"
        );
    }

    pub async fn acquire_admin_blocking_permit(
        &self,
    ) -> std::result::Result<OwnedSemaphorePermit, String> {
        self.admin_blocking
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| "admin blocking executor unavailable".to_string())
    }

    /// Apply `[llm]` as it is on disk to the running daemon, for edits made
    /// outside it (`mxr config set llm.*`, a text editor). What was learned
    /// about the routes is forgotten with the old providers.
    pub async fn reload_llm_config_from_disk(&self) -> std::result::Result<(), String> {
        let _writing = self.config_write.lock().await;
        self.sync_llm_from_disk()
    }

    /// `[llm]` as it is on disk, applied to the running daemon. The caller
    /// holds `config_write`.
    fn sync_llm_from_disk(&self) -> std::result::Result<(), String> {
        let mut config = mxr_config::load_config().map_err(|e| e.to_string())?;
        self.mask_for_restore(&mut config);
        apply_llm_config_to_runtime(&self.llm, &config.llm);
        self.config.write().llm = config.llm;
        Ok(())
    }

    /// A restored workspace stays paused: AI and semantic search are off in
    /// the running daemon until it is activated, whatever the file says. The
    /// file itself is never written with this mask.
    fn mask_for_restore(&self, config: &mut mxr_config::MxrConfig) {
        if self.is_restore_pending() {
            config.llm.enabled = false;
            config.llm.overrides = Default::default();
            config.search.semantic.enabled = false;
            config.search.semantic.auto_download_models = false;
        }
    }

    pub async fn mutate_config<F>(
        &self,
        mutator: F,
    ) -> std::result::Result<mxr_config::MxrConfig, String>
    where
        F: FnOnce(&mut mxr_config::MxrConfig),
    {
        self.try_mutate_config(|config| {
            mutator(config);
            Ok(())
        })
        .await
    }

    /// Change the config file and the running daemon together. The change is
    /// made to the file's own current contents, never to the daemon's copy:
    /// the file is the source of every write, because `mxr config set` and an
    /// editor change it behind the daemon's back and the daemon's copy can be
    /// older. The mutator sees what is on disk, may refuse after looking at
    /// it, and what it leaves is saved and then installed in memory the way a
    /// reload installs it (restore mask and runtime application included).
    pub async fn try_mutate_config<F>(
        &self,
        mutator: F,
    ) -> std::result::Result<mxr_config::MxrConfig, String>
    where
        F: FnOnce(&mut mxr_config::MxrConfig) -> std::result::Result<(), String>,
    {
        let _writing = self.config_write.lock().await;
        let mut seen = None;
        let result = mxr_config::update_config(|config| {
            seen = Some(config.clone());
            mutator(config).map_err(ConfigChangeError::Refused)?;
            Ok::<_, ConfigChangeError>(config.clone())
        });
        match result {
            Ok(mut saved) => {
                mxr_config::apply_env_overrides(&mut saved);
                self.install_config(saved).await
            }
            Err(ConfigChangeError::Refused(reason)) => {
                if let Some(mut on_disk) = seen {
                    mxr_config::apply_env_overrides(&mut on_disk);
                    if let Err(error) = self.install_config(on_disk).await {
                        tracing::warn!(%error, "couldn't apply the config found on disk");
                    }
                }
                Err(reason)
            }
            Err(ConfigChangeError::Failed(error)) => Err(error.to_string()),
        }
    }

    /// Put a config that is already on disk into the running daemon. The
    /// caller holds `config_write`. Returns what was installed.
    async fn install_config(
        &self,
        mut config: mxr_config::MxrConfig,
    ) -> std::result::Result<mxr_config::MxrConfig, String> {
        self.mask_for_restore(&mut config);
        #[cfg(test)]
        if self._test_attachment_dir.is_some() && !self.config.read().search.semantic.enabled {
            disable_semantic_in_unit_tests(&mut config);
        }
        self.semantic
            .apply_config(config.search.semantic.clone())
            .await
            .map_err(|e| e.to_string())?;
        apply_llm_config_to_runtime(&self.llm, &config.llm);
        let _assessment_config = self.assessment_config_gate.write().await;
        if self.config.read().todo.trusted_authentication_services
            != config.todo.trusted_authentication_services
        {
            self.store
                .sync_receiver_authority(&config.todo.trusted_authentication_services)
                .await
                .map_err(|error| error.to_string())?;
        }
        *self.config.write() = config.clone();
        Ok(config)
    }

    #[cfg(test)]
    pub async fn set_config_for_test(&self, config: mxr_config::MxrConfig) {
        self.semantic
            .apply_config(config.search.semantic.clone())
            .await
            .expect("apply semantic config");
        apply_llm_config_to_runtime(&self.llm, &config.llm);
        let _ = crate::handler::assessments::BEFORE_AUTHORITY_WRITE.try_with(|observe| observe());
        let _assessment_config = self.assessment_config_gate.write().await;
        if self.config.read().todo.trusted_authentication_services
            != config.todo.trusted_authentication_services
        {
            self.store
                .sync_receiver_authority(&config.todo.trusted_authentication_services)
                .await
                .expect("invalidate receiver authority");
        }
        *self.config.write() = config;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn default_provider(&self) -> Arc<dyn MailSyncProvider> {
        self.runtime
            .read()
            .default_provider
            .clone()
            .expect("no sync-capable accounts configured")
    }

    pub fn default_account_id_opt(&self) -> Option<AccountId> {
        self.runtime
            .read()
            .default_provider
            .as_ref()
            .map(|provider| provider.account_id().clone())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn default_account_id(&self) -> AccountId {
        self.default_provider().account_id().clone()
    }

    pub fn sync_provider_for_account(
        &self,
        account_id: &AccountId,
    ) -> Option<Arc<dyn MailSyncProvider>> {
        if self.is_restore_pending() {
            return None;
        }
        self.runtime.read().providers.get(account_id).cloned()
    }

    pub fn get_provider(
        &self,
        account_id: Option<&AccountId>,
    ) -> std::result::Result<Arc<dyn MailSyncProvider>, String> {
        self.ensure_effects_allowed()?;
        let runtime = self.runtime.read();
        match account_id {
            Some(id) => runtime
                .providers
                .get(id)
                .cloned()
                .ok_or_else(|| format!("No sync provider configured for account {id}")),
            None => runtime
                .default_provider
                .clone()
                .ok_or_else(|| "no sync-capable accounts configured".to_string()),
        }
    }

    pub fn send_provider_for_account(
        &self,
        account_id: &AccountId,
    ) -> std::result::Result<Arc<dyn MailSendProvider>, String> {
        self.ensure_effects_allowed()?;
        self.runtime
            .read()
            .send_providers
            .get(account_id)
            .cloned()
            .ok_or_else(|| format!("No send provider configured for account {account_id}"))
    }

    /// Get send provider for a specific account, or the default when no account is specified.
    pub fn get_send_provider(
        &self,
        account_id: Option<&AccountId>,
    ) -> Option<Arc<dyn MailSendProvider>> {
        if self.is_restore_pending() {
            return None;
        }
        let runtime = self.runtime.read();
        match account_id {
            Some(id) => runtime.send_providers.get(id).cloned(),
            None => runtime.default_send_provider.clone(),
        }
    }

    pub fn runtime_account_ids(&self) -> Vec<AccountId> {
        let runtime = self.runtime.read();
        runtime
            .providers
            .keys()
            .chain(runtime.send_providers.keys())
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn sync_provider_entries(&self) -> Vec<(AccountId, Arc<dyn MailSyncProvider>)> {
        self.runtime
            .read()
            .providers
            .iter()
            .map(|(account_id, provider)| (account_id.clone(), provider.clone()))
            .collect()
    }

    #[cfg(test)]
    pub fn add_sync_provider_for_test(&self, provider: Arc<dyn MailSyncProvider>) {
        self.runtime
            .write()
            .providers
            .insert(provider.account_id().clone(), provider);
    }

    #[cfg(test)]
    pub fn remove_sync_provider_for_test(&self, account_id: &AccountId) {
        self.runtime.write().providers.remove(account_id);
    }

    pub fn mark_sync_loop_spawned(&self, account_id: &AccountId) -> bool {
        self.sync_loop_accounts.lock().insert(account_id.clone())
    }

    pub async fn reload_accounts_from_disk(self: &Arc<Self>) -> std::result::Result<(), String> {
        let _writing = self.config_write.lock().await;
        let mut config = mxr_config::load_config().map_err(|e| e.to_string())?;
        if self.is_restore_pending() {
            config.llm.enabled = false;
            config.llm.overrides = Default::default();
            config.search.semantic.enabled = false;
            config.search.semantic.auto_download_models = false;
        }
        mxr_sdk::daemon_process::clear_fake_only_identity_record().map_err(|error| {
            format!("failed to clear fake-only daemon identity before account reload: {error}")
        })?;
        let before = owned_sets_by_account(&self.store)
            .await
            .map_err(|e| e.to_string())?;
        let provider_setup = Self::create_providers_from_config(&config, &self.store)
            .await
            .map_err(|e| e.to_string())?;
        let after = match owned_sets_by_account(&self.store).await {
            Ok(after) => after,
            Err(err) => {
                for (account_id, _) in &before {
                    crate::chimes::emit_daemon_event(
                        self,
                        mxr_protocol::DaemonEvent::AccountAddressesChanged {
                            account_id: account_id.clone(),
                        },
                    );
                }
                return Err(err.to_string());
            }
        };
        self.sync_error_chimes
            .retain_accounts(&provider_setup.providers.keys().cloned().collect());

        self.refresh_account_addresses().await;
        for account_id in accounts_with_changed_addresses(&before, &after) {
            self.owe_direction_repair(&account_id);
            match crate::handler::diagnostics_impl::reconcile_account_directions(self, &account_id)
                .await
            {
                Ok(changes) => tracing::info!(
                    account = %account_id,
                    to_outbound = changes.to_outbound,
                    to_inbound = changes.to_inbound,
                    "reclassified stored mail after a config address change"
                ),
                Err(error) => tracing::warn!(
                    account = %account_id,
                    %error,
                    "could not reclassify stored mail after a config address change"
                ),
            }
            crate::handler::diagnostics_impl::refresh_direction_derived(self, &account_id).await;
            crate::chimes::emit_daemon_event(
                self,
                mxr_protocol::DaemonEvent::AccountAddressesChanged { account_id },
            );
        }
        {
            let mut runtime = self.runtime.write();
            *runtime = ProviderRuntime {
                providers: provider_setup.providers,
                send_providers: provider_setup.send_providers,
                default_provider: provider_setup.default_provider,
                default_send_provider: provider_setup.default_send_provider,
            };
        }
        self.signal_providers_reloaded();
        self.semantic
            .apply_config(config.search.semantic.clone())
            .await
            .map_err(|e| e.to_string())?;
        apply_llm_config_to_runtime(&self.llm, &config.llm);
        let _assessment_config = self.assessment_config_gate.write().await;
        if self.config.read().todo.trusted_authentication_services
            != config.todo.trusted_authentication_services
        {
            self.store
                .sync_receiver_authority(&config.todo.trusted_authentication_services)
                .await
                .map_err(|error| error.to_string())?;
        }
        *self.config.write() = config;
        if mxr_sdk::daemon_process::read_daemon_pid_file() == Some(std::process::id()) {
            mxr_sdk::daemon_process::write_daemon_identity_file_with_fake_only(
                self.is_fake_only_profile().await,
            );
        }
        crate::loops::spawn_sync_loops(self.clone());
        Ok(())
    }

    pub(crate) async fn is_fake_only_profile(&self) -> bool {
        let config = self.config_snapshot();
        if !config_is_fake_only(&config) {
            return false;
        }
        let Ok(stored_accounts) = self.store.list_all_accounts().await else {
            return false;
        };
        !stored_accounts.is_empty()
            && stored_accounts.iter().all(|account| {
                let sync_ok = account.sync_backend.as_ref().is_none_or(|backend| {
                    backend.provider_kind == mxr_core::types::ProviderKind::Fake
                });
                let send_ok = account.send_backend.as_ref().is_none_or(|backend| {
                    backend.provider_kind == mxr_core::types::ProviderKind::Fake
                });
                sync_ok
                    && send_ok
                    && (account.sync_backend.is_some() || account.send_backend.is_some())
            })
    }
}

pub(crate) fn config_is_fake_only(config: &mxr_config::MxrConfig) -> bool {
    !config.accounts.is_empty()
        && config.accounts.values().all(|account| {
            let sync_ok = account
                .sync
                .as_ref()
                .is_none_or(|sync| matches!(sync, mxr_config::SyncProviderConfig::Fake));
            let send_ok = account
                .send
                .as_ref()
                .is_none_or(|send| matches!(send, mxr_config::SendProviderConfig::Fake));
            sync_ok && send_ok && (account.sync.is_some() || account.send.is_some())
        })
}

impl AppState {
    /// Stop the search index worker the way a panicking index job does: the
    /// task ends and every later request finds a closed channel. Lets tests
    /// reach the "search is dead for the rest of the process" state without a
    /// panicking tantivy fixture.
    #[cfg(test)]
    pub async fn abort_search_worker(&self) {
        if let Some(task) =
            RuntimeTasks::take_named(&self.runtime_tasks.search_worker, "search_worker")
        {
            task.handle.abort();
            let _ = task.handle.await;
        }
    }

    #[cfg(test)]
    pub async fn in_memory() -> anyhow::Result<Self> {
        let (state, _) = Self::in_memory_with_fake().await?;
        Ok(state)
    }

    #[cfg(test)]
    pub async fn in_memory_with_sync_provider(
        account: Account,
        provider: Arc<dyn MailSyncProvider>,
        send_provider: Option<Arc<dyn MailSendProvider>>,
    ) -> anyhow::Result<Self> {
        debug_assert_eq!(provider.account_id(), &account.id);

        let mut config = mxr_config::MxrConfig::default();
        let attachment_dir = test_attachment_dir()?;
        config.general.attachment_dir = attachment_dir.path().to_path_buf();
        disable_semantic_in_unit_tests(&mut config);
        let store = Arc::new(Store::in_memory().await?);
        let runtime_tasks = RuntimeTasks::default();
        let background_db = Arc::new(Semaphore::new(BACKGROUND_DB_PERMITS));
        let (search, search_worker) = SearchServiceHandle::start(SearchIndex::in_memory()?);
        runtime_tasks.set_search_worker(search_worker);
        let (semantic, semantic_worker) = SemanticServiceHandle::start(
            SemanticEngine::new(
                store.clone(),
                &std::env::temp_dir(),
                config.search.semantic.clone(),
            ),
            background_db.clone(),
            Arc::new(mxr_semantic::PowerState::default),
        );
        runtime_tasks.set_semantic_worker(semantic_worker);
        let llm = build_llm_runtime(&config.llm);
        let (relationship, relationship_worker) =
            RelationshipServiceHandle::start(store.clone(), llm.clone(), background_db.clone());
        runtime_tasks.set_relationship_worker(relationship_worker);
        let (contacts_refresh, contacts_refresh_worker) =
            ContactsRefreshHandle::start(store.clone(), background_db.clone());
        runtime_tasks.set_contacts_refresh_worker(contacts_refresh_worker);
        let sync_engine = Arc::new(SyncEngine::new(store.clone(), search.clone()));

        store.insert_account(&account).await?;

        let account_id = account.id.clone();
        let mut providers = HashMap::new();
        providers.insert(account_id.clone(), provider.clone());

        let mut send_providers = HashMap::new();
        if let Some(send_provider) = &send_provider {
            send_providers.insert(account_id.clone(), send_provider.clone());
        }

        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (shutdown_tx, _) = watch::channel(false);
        let (reload_tx, _) = watch::channel(0u64);
        let admin_blocking = Arc::new(Semaphore::new(2));

        let activity = crate::activity::Recorder::spawn(store.clone(), &config.activity);
        Ok(Self {
            _daemon_lock: None,
            remote_lifecycle: Default::default(),
            restore_pending: std::sync::atomic::AtomicBool::new(false),
            _test_attachment_dir: Some(attachment_dir),
            store,
            locale: mxr_core::i18n::DEFAULT_LOCALE,
            activity,
            search,
            semantic,
            sorting_power_saving: ParkingMutex::new(None),
            relationship,
            contacts_refresh,
            llm,
            llm_state_path: None,
            sync_engine,
            account_addresses: Arc::new(mxr_core::types::InMemoryAccountAddressLookup::new()),
            rule_mutation_gate: Default::default(),
            treatment_previews: Default::default(),
            sweep_previews: Default::default(),
            purge_previews: Default::default(),
            selection_previews: Default::default(),
            category_rule_previews: Default::default(),
            category_previews: Default::default(),
            compose_proposals: Default::default(),
            sweep_gate: Default::default(),
            gist_queue: Default::default(),
            companion_apps: Default::default(),
            assistant: Default::default(),
            runtime: RwLock::new(ProviderRuntime {
                providers,
                send_providers,
                default_provider: Some(provider),
                default_send_provider: send_provider,
            }),
            draft_operation_locks: ParkingMutex::new(HashMap::new()),
            todo_move_locks: ParkingMutex::new(HashMap::new()),
            attachment_materialization_locks: ParkingMutex::new(HashMap::new()),
            archive_runners: ParkingMutex::new(HashMap::new()),
            asks_llm_active: ParkingMutex::new(HashSet::new()),
            importance_watch_active: ParkingMutex::new(HashSet::new()),
            provider_operation_locks: ParkingMutex::new(HashMap::new()),
            search_reindex: TokioMutex::new(HashSet::new()),
            forget_drain: crate::message_deletion::ForgetDrainGate::default(),
            sync_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_notifies: ParkingMutex::new(HashMap::new()),
            event_tx,
            event_changes: Default::default(),
            sync_error_chimes: Default::default(),
            start_time: Instant::now(),
            wrapped_cache: ParkingMutex::new(HashMap::new()),
            wrapped_last_read: ParkingMutex::new(None),
            wrapped_generation: std::sync::atomic::AtomicU64::new(0),
            mode_cache: Default::default(),
            history_cache: Default::default(),
            reply_context_cache: ParkingMutex::new(HashMap::new()),
            analytics_startup_repair_done: std::sync::atomic::AtomicBool::new(false),
            lexical_search_warmed: std::sync::atomic::AtomicBool::new(false),
            lexical_content_stale: std::sync::OnceLock::new(),
            config: RwLock::new(config),
            assessment_config_gate: tokio::sync::RwLock::new(()),
            sender_facts_gate: tokio::sync::RwLock::new(()),
            shutdown_tx,
            reload_tx,
            runtime_tasks,
            draft_sync_notify: Arc::new(Notify::new()),
            provider_push_notify: Arc::new(Notify::new()),
            search_reindex_notify: Arc::new(Notify::new()),
            admin_blocking,
            config_write: Default::default(),
            attachment_prefetch: Default::default(),
            retitled_accounts: Default::default(),
            delivery_prefetch_backoff: ParkingMutex::new(HashMap::new()),
            auth_sessions: ParkingMutex::new(HashMap::new()),
            sync_runs: ParkingMutex::new(HashMap::new()),
            direction_repair_owed: ParkingMutex::new(HashSet::new()),
            next_background_claim: std::sync::atomic::AtomicU64::new(1),
        })
    }

    #[cfg(test)]
    pub async fn in_memory_without_accounts() -> anyhow::Result<Self> {
        Self::in_memory_without_accounts_with_config(mxr_config::MxrConfig::default()).await
    }

    #[cfg(test)]
    pub async fn in_memory_without_accounts_with_config(
        mut config: mxr_config::MxrConfig,
    ) -> anyhow::Result<Self> {
        let attachment_dir = test_attachment_dir()?;
        config.general.attachment_dir = attachment_dir.path().to_path_buf();
        disable_semantic_in_unit_tests(&mut config);
        let store = Arc::new(Store::in_memory().await?);
        let runtime_tasks = RuntimeTasks::default();
        let background_db = Arc::new(Semaphore::new(BACKGROUND_DB_PERMITS));
        let (search, search_worker) = SearchServiceHandle::start(SearchIndex::in_memory()?);
        runtime_tasks.set_search_worker(search_worker);
        let (semantic, semantic_worker) = SemanticServiceHandle::start(
            SemanticEngine::new(
                store.clone(),
                &std::env::temp_dir(),
                config.search.semantic.clone(),
            ),
            background_db.clone(),
            Arc::new(mxr_semantic::PowerState::default),
        );
        runtime_tasks.set_semantic_worker(semantic_worker);
        let llm = build_llm_runtime(&config.llm);
        let (relationship, relationship_worker) =
            RelationshipServiceHandle::start(store.clone(), llm.clone(), background_db.clone());
        runtime_tasks.set_relationship_worker(relationship_worker);
        let (contacts_refresh, contacts_refresh_worker) =
            ContactsRefreshHandle::start(store.clone(), background_db.clone());
        runtime_tasks.set_contacts_refresh_worker(contacts_refresh_worker);
        let sync_engine = Arc::new(SyncEngine::new(store.clone(), search.clone()));
        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (shutdown_tx, _) = watch::channel(false);
        let (reload_tx, _) = watch::channel(0u64);
        let admin_blocking = Arc::new(Semaphore::new(2));

        let activity = crate::activity::Recorder::spawn(store.clone(), &config.activity);
        Ok(Self {
            _daemon_lock: None,
            remote_lifecycle: Default::default(),
            restore_pending: std::sync::atomic::AtomicBool::new(false),
            _test_attachment_dir: Some(attachment_dir),
            store,
            locale: mxr_core::i18n::DEFAULT_LOCALE,
            activity,
            search,
            semantic,
            sorting_power_saving: ParkingMutex::new(None),
            relationship,
            contacts_refresh,
            llm,
            llm_state_path: None,
            sync_engine,
            account_addresses: Arc::new(mxr_core::types::InMemoryAccountAddressLookup::new()),
            rule_mutation_gate: Default::default(),
            treatment_previews: Default::default(),
            sweep_previews: Default::default(),
            purge_previews: Default::default(),
            selection_previews: Default::default(),
            category_rule_previews: Default::default(),
            category_previews: Default::default(),
            compose_proposals: Default::default(),
            sweep_gate: Default::default(),
            gist_queue: Default::default(),
            companion_apps: Default::default(),
            assistant: Default::default(),
            runtime: RwLock::new(ProviderRuntime {
                providers: HashMap::new(),
                send_providers: HashMap::new(),
                default_provider: None,
                default_send_provider: None,
            }),
            draft_operation_locks: ParkingMutex::new(HashMap::new()),
            todo_move_locks: ParkingMutex::new(HashMap::new()),
            attachment_materialization_locks: ParkingMutex::new(HashMap::new()),
            archive_runners: ParkingMutex::new(HashMap::new()),
            asks_llm_active: ParkingMutex::new(HashSet::new()),
            importance_watch_active: ParkingMutex::new(HashSet::new()),
            provider_operation_locks: ParkingMutex::new(HashMap::new()),
            search_reindex: TokioMutex::new(HashSet::new()),
            forget_drain: crate::message_deletion::ForgetDrainGate::default(),
            sync_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_loop_accounts: ParkingMutex::new(HashSet::new()),
            idle_notifies: ParkingMutex::new(HashMap::new()),
            event_tx,
            event_changes: Default::default(),
            sync_error_chimes: Default::default(),
            start_time: Instant::now(),
            wrapped_cache: ParkingMutex::new(HashMap::new()),
            wrapped_last_read: ParkingMutex::new(None),
            wrapped_generation: std::sync::atomic::AtomicU64::new(0),
            mode_cache: Default::default(),
            history_cache: Default::default(),
            reply_context_cache: ParkingMutex::new(HashMap::new()),
            analytics_startup_repair_done: std::sync::atomic::AtomicBool::new(false),
            lexical_search_warmed: std::sync::atomic::AtomicBool::new(false),
            lexical_content_stale: std::sync::OnceLock::new(),
            config: RwLock::new(config),
            assessment_config_gate: tokio::sync::RwLock::new(()),
            sender_facts_gate: tokio::sync::RwLock::new(()),
            shutdown_tx,
            reload_tx,
            runtime_tasks,
            draft_sync_notify: Arc::new(Notify::new()),
            provider_push_notify: Arc::new(Notify::new()),
            search_reindex_notify: Arc::new(Notify::new()),
            admin_blocking,
            config_write: Default::default(),
            attachment_prefetch: Default::default(),
            retitled_accounts: Default::default(),
            delivery_prefetch_backoff: ParkingMutex::new(HashMap::new()),
            auth_sessions: ParkingMutex::new(HashMap::new()),
            sync_runs: ParkingMutex::new(HashMap::new()),
            direction_repair_owed: ParkingMutex::new(HashSet::new()),
            next_background_claim: std::sync::atomic::AtomicU64::new(1),
        })
    }

    #[cfg(test)]
    pub async fn in_memory_with_fake(
    ) -> anyhow::Result<(Self, Arc<mxr_provider_fake::FakeProvider>)> {
        Self::in_memory_with_fake_config(mxr_config::MxrConfig::default()).await
    }

    #[cfg(test)]
    pub async fn in_memory_with_fake_config(
        config: mxr_config::MxrConfig,
    ) -> anyhow::Result<(Self, Arc<mxr_provider_fake::FakeProvider>)> {
        Self::in_memory_with_fake_index(config, SearchIndex::in_memory()?).await
    }

    /// [`Self::in_memory_with_fake_config`] over a search index the test
    /// opened (for example in a temp directory), not a RAM one.
    #[cfg(test)]
    pub async fn in_memory_with_fake_index(
        config: mxr_config::MxrConfig,
        index: SearchIndex,
    ) -> anyhow::Result<(Self, Arc<mxr_provider_fake::FakeProvider>)> {
        Self::in_memory_with_fake_provider(config, index, mxr_provider_fake::FakeProvider::new)
            .await
    }

    /// [`Self::in_memory_with_fake_index`] with the fake provider built by
    /// the test (for example over a large demo dataset) from the account id.
    #[cfg(test)]
    pub async fn in_memory_with_fake_provider(
        mut config: mxr_config::MxrConfig,
        index: SearchIndex,
        make_provider: impl FnOnce(AccountId) -> mxr_provider_fake::FakeProvider,
    ) -> anyhow::Result<(Self, Arc<mxr_provider_fake::FakeProvider>)> {
        let attachment_dir = test_attachment_dir()?;
        config.general.attachment_dir = attachment_dir.path().to_path_buf();
        disable_semantic_in_unit_tests(&mut config);
        let store = Arc::new(Store::in_memory().await?);
        let runtime_tasks = RuntimeTasks::default();
        let background_db = Arc::new(Semaphore::new(BACKGROUND_DB_PERMITS));
        let (search, search_worker) = SearchServiceHandle::start(index);
        runtime_tasks.set_search_worker(search_worker);
        let (semantic, semantic_worker) = SemanticServiceHandle::start(
            SemanticEngine::new(
                store.clone(),
                &std::env::temp_dir(),
                config.search.semantic.clone(),
            ),
            background_db.clone(),
            Arc::new(mxr_semantic::PowerState::default),
        );
        runtime_tasks.set_semantic_worker(semantic_worker);
        let llm = build_llm_runtime(&config.llm);
        let (relationship, relationship_worker) =
            RelationshipServiceHandle::start(store.clone(), llm.clone(), background_db.clone());
        runtime_tasks.set_relationship_worker(relationship_worker);
        let (contacts_refresh, contacts_refresh_worker) =
            ContactsRefreshHandle::start(store.clone(), background_db.clone());
        runtime_tasks.set_contacts_refresh_worker(contacts_refresh_worker);
        let sync_engine = Arc::new(SyncEngine::new(store.clone(), search.clone()));

        let account_id = AccountId::new();
        let account = Account {
            id: account_id.clone(),
            name: "Fake Account".to_string(),
            email: "user@example.com".to_string(),
            sync_backend: Some(BackendRef {
                provider_kind: ProviderKind::Fake,
                config_key: "fake".to_string(),
            }),
            send_backend: None,
            enabled: true,
        };
        store.insert_account(&account).await?;

        let fake = Arc::new(make_provider(account_id.clone()));
        let provider: Arc<dyn MailSyncProvider> = fake.clone();
        let send_provider: Option<Arc<dyn MailSendProvider>> = Some(fake.clone());

        let mut providers = HashMap::new();
        let mut send_providers = HashMap::new();
        providers.insert(account_id.clone(), provider.clone());
        send_providers.insert(account_id, fake.clone() as Arc<dyn MailSendProvider>);

        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (shutdown_tx, _) = watch::channel(false);
        let (reload_tx, _) = watch::channel(0u64);
        let admin_blocking = Arc::new(Semaphore::new(2));

        let activity = crate::activity::Recorder::spawn(store.clone(), &config.activity);
        Ok((
            Self {
                _daemon_lock: None,
                remote_lifecycle: Default::default(),
                restore_pending: std::sync::atomic::AtomicBool::new(false),
                _test_attachment_dir: Some(attachment_dir),
                store,
                locale: mxr_core::i18n::DEFAULT_LOCALE,
                activity,
                search,
                semantic,
                sorting_power_saving: ParkingMutex::new(None),
                relationship,
                contacts_refresh,
                llm,
                llm_state_path: None,
                sync_engine,
                account_addresses: Arc::new(mxr_core::types::InMemoryAccountAddressLookup::new()),
                rule_mutation_gate: Default::default(),
                treatment_previews: Default::default(),
                sweep_previews: Default::default(),
                purge_previews: Default::default(),
                selection_previews: Default::default(),
                category_rule_previews: Default::default(),
                category_previews: Default::default(),
                compose_proposals: Default::default(),
                sweep_gate: Default::default(),
                gist_queue: Default::default(),
                companion_apps: Default::default(),
                assistant: Default::default(),
                runtime: RwLock::new(ProviderRuntime {
                    providers,
                    send_providers,
                    default_provider: Some(provider),
                    default_send_provider: send_provider,
                }),
                draft_operation_locks: ParkingMutex::new(HashMap::new()),
                todo_move_locks: ParkingMutex::new(HashMap::new()),
                attachment_materialization_locks: ParkingMutex::new(HashMap::new()),
                archive_runners: ParkingMutex::new(HashMap::new()),
                asks_llm_active: ParkingMutex::new(HashSet::new()),
                importance_watch_active: ParkingMutex::new(HashSet::new()),
                provider_operation_locks: ParkingMutex::new(HashMap::new()),
                search_reindex: TokioMutex::new(HashSet::new()),
                forget_drain: crate::message_deletion::ForgetDrainGate::default(),
                sync_loop_accounts: ParkingMutex::new(HashSet::new()),
                idle_loop_accounts: ParkingMutex::new(HashSet::new()),
                idle_notifies: ParkingMutex::new(HashMap::new()),
                event_tx,
                event_changes: Default::default(),
                sync_error_chimes: Default::default(),
                start_time: Instant::now(),
                wrapped_cache: ParkingMutex::new(HashMap::new()),
                wrapped_last_read: ParkingMutex::new(None),
                wrapped_generation: std::sync::atomic::AtomicU64::new(0),
                mode_cache: Default::default(),
                history_cache: Default::default(),
                reply_context_cache: ParkingMutex::new(HashMap::new()),
                analytics_startup_repair_done: std::sync::atomic::AtomicBool::new(false),
                lexical_search_warmed: std::sync::atomic::AtomicBool::new(false),
                lexical_content_stale: std::sync::OnceLock::new(),
                config: RwLock::new(config),
                assessment_config_gate: tokio::sync::RwLock::new(()),
                sender_facts_gate: tokio::sync::RwLock::new(()),
                shutdown_tx,
                reload_tx,
                runtime_tasks,
                draft_sync_notify: Arc::new(Notify::new()),
                provider_push_notify: Arc::new(Notify::new()),
                search_reindex_notify: Arc::new(Notify::new()),
                admin_blocking,
                config_write: Default::default(),
                attachment_prefetch: Default::default(),
                retitled_accounts: Default::default(),
                delivery_prefetch_backoff: ParkingMutex::new(HashMap::new()),
                auth_sessions: ParkingMutex::new(HashMap::new()),
                sync_runs: ParkingMutex::new(HashMap::new()),
                direction_repair_owed: ParkingMutex::new(HashSet::new()),
                next_background_claim: std::sync::atomic::AtomicU64::new(1),
            },
            fake,
        ))
    }

    pub fn socket_path() -> std::path::PathBuf {
        mxr_config::socket_path()
    }

    #[cfg(test)]
    pub fn set_attachment_dir_for_tests(&self, path: std::path::PathBuf) {
        self.config.write().general.attachment_dir = path;
    }
}

#[cfg(test)]
fn test_attachment_dir() -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix("mxr-attachments-test-")
        .tempdir()
}

#[cfg(test)]
fn disable_semantic_in_unit_tests(config: &mut mxr_config::MxrConfig) {
    config.search.semantic.enabled = false;
    config.search.semantic.auto_download_models = false;
}

/// A lexical index opened at startup, plus the path to mark once it is rebuilt
/// when the index was built from older text than the reader now produces.
struct OpenedSearchIndex {
    index: SearchIndex,
    stale_content_path: Option<std::path::PathBuf>,
}

async fn open_search_index(
    index_path: &std::path::Path,
    store: &Store,
) -> anyhow::Result<OpenedSearchIndex> {
    let existed = index_path.join("meta.json").exists();
    let index = open_search_index_files(index_path, store).await?;
    if !existed {
        mxr_search::record_lexical_content_version(index_path)?;
        return Ok(OpenedSearchIndex {
            index,
            stale_content_path: None,
        });
    }
    let stale = !mxr_search::lexical_content_is_current(index_path);
    Ok(OpenedSearchIndex {
        index,
        stale_content_path: stale.then(|| index_path.to_path_buf()),
    })
}

async fn open_search_index_files(
    index_path: &std::path::Path,
    store: &Store,
) -> anyhow::Result<SearchIndex> {
    match SearchIndex::open_with_rebuild_status(index_path) {
        Ok((index, rebuilt)) => {
            if rebuilt {
                store
                    .insert_event(
                        "warn",
                        "search",
                        "Lexical index rebuilt",
                        None,
                        Some("reason=schema_mismatch"),
                    )
                    .await?;
            }
            Ok(index)
        }
        Err(error) if search_error_requires_repair(&error.to_string()) => {
            tracing::warn!("Search index open failed, rebuilding from SQLite: {error}");
            if index_path.exists() {
                std::fs::remove_dir_all(index_path)?;
            }
            std::fs::create_dir_all(index_path)?;
            let (index, _) = SearchIndex::open_with_rebuild_status(index_path)?;
            let details = format!("reason=startup_repair error={error}");
            store
                .insert_event(
                    "warn",
                    "search",
                    "Lexical index rebuilt",
                    None,
                    Some(&details),
                )
                .await?;
            Ok(index)
        }
        Err(error) => Err(error.into()),
    }
}

fn search_error_requires_repair(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    !(lower.contains("lockbusy")
        || lower.contains("lockfile")
        || lower.contains("could not acquire lock")
        || lower.contains("failed to acquire index lock")
        || lower.contains("failed to acquire lockfile")
        || lower.contains("already an `indexwriter` working")
        || lower.contains("already an indexwriter working"))
}

fn build_outlook_sync_provider(
    client_id: &Option<String>,
    token_ref: &str,
    tenant: mxr_provider_outlook::OutlookTenant,
    account_id: &mxr_core::AccountId,
    email: &str,
    key: &str,
) -> anyhow::Result<Option<Arc<dyn MailSyncProvider>>> {
    let cid = client_id
        .clone()
        .or_else(|| mxr_provider_outlook::BUNDLED_CLIENT_ID.map(String::from))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Outlook account '{key}' has no client_id and no bundled OUTLOOK_CLIENT_ID was compiled in"
            )
        })?;
    let auth = std::sync::Arc::new(crate::provider_credentials::outlook_auth(
        cid,
        token_ref.to_string(),
        tenant,
    ));
    let token_fn: std::sync::Arc<
        dyn Fn() -> futures::future::BoxFuture<'static, anyhow::Result<String>> + Send + Sync,
    > = std::sync::Arc::new(move || {
        let auth = auth.clone();
        Box::pin(async move {
            auth.get_valid_access_token()
                .await
                .map_err(|e| anyhow::anyhow!(e))
        })
    });
    let factory = mxr_provider_imap::XOAuth2ImapSessionFactory::new(
        "outlook.office365.com".to_string(),
        993,
        email.to_string(),
        token_fn,
    );
    Ok(Some(
        Arc::new(mxr_provider_imap::ImapProvider::with_session_factory(
            account_id.clone(),
            mxr_provider_imap::config::ImapConfig::new(
                "outlook.office365.com".to_string(),
                993,
                email.to_string(),
                String::new(),
                true,
                true,
            ),
            Box::new(factory),
        )) as Arc<dyn MailSyncProvider>,
    ))
}

fn sync_provider_kind(sync: Option<&mxr_config::SyncProviderConfig>) -> Option<ProviderKind> {
    match sync {
        Some(mxr_config::SyncProviderConfig::Gmail { .. }) => Some(ProviderKind::Gmail),
        Some(mxr_config::SyncProviderConfig::Imap { .. }) => Some(ProviderKind::Imap),
        Some(mxr_config::SyncProviderConfig::OutlookPersonal { .. }) => {
            Some(ProviderKind::OutlookPersonal)
        }
        Some(mxr_config::SyncProviderConfig::OutlookWork { .. }) => Some(ProviderKind::OutlookWork),
        Some(mxr_config::SyncProviderConfig::Jmap { .. }) => Some(ProviderKind::Jmap),
        Some(mxr_config::SyncProviderConfig::Pop3 { .. }) => Some(ProviderKind::Pop3),
        Some(mxr_config::SyncProviderConfig::Fake) => Some(ProviderKind::Fake),
        None => None,
    }
}

fn resolve_gmail_runtime_credentials(
    credential_source: mxr_config::GmailCredentialSource,
    client_id: &str,
    client_secret: Option<&str>,
) -> Option<(String, String)> {
    match credential_source {
        mxr_config::GmailCredentialSource::Bundled => match (
            mxr_provider_gmail::auth::BUNDLED_CLIENT_ID,
            mxr_provider_gmail::auth::BUNDLED_CLIENT_SECRET,
        ) {
            (Some(id), Some(secret)) => Some((id.to_string(), secret.to_string())),
            _ if !client_id.trim().is_empty()
                && !client_secret.unwrap_or_default().trim().is_empty() =>
            {
                Some((
                    client_id.to_string(),
                    client_secret.unwrap_or_default().to_string(),
                ))
            }
            _ => None,
        },
        mxr_config::GmailCredentialSource::Custom => {
            if client_id.trim().is_empty() || client_secret.unwrap_or_default().trim().is_empty() {
                None
            } else {
                Some((
                    client_id.to_string(),
                    client_secret.unwrap_or_default().to_string(),
                ))
            }
        }
    }
}

fn send_provider_kind(send: Option<&mxr_config::SendProviderConfig>) -> Option<ProviderKind> {
    match send {
        Some(mxr_config::SendProviderConfig::Gmail) => Some(ProviderKind::Gmail),
        Some(mxr_config::SendProviderConfig::Jmap) => Some(ProviderKind::Jmap),
        Some(mxr_config::SendProviderConfig::Smtp { .. }) => Some(ProviderKind::Smtp),
        Some(mxr_config::SendProviderConfig::OutlookPersonal { .. }) => {
            Some(ProviderKind::OutlookPersonal)
        }
        Some(mxr_config::SendProviderConfig::OutlookWork { .. }) => Some(ProviderKind::OutlookWork),
        Some(mxr_config::SendProviderConfig::Fake) => Some(ProviderKind::Fake),
        None => None,
    }
}

/// The one rule for an account's owned addresses: the `accounts` row's email
/// is always primary, and every `account_addresses` row is an owned alias.
/// Reads committed store data, so a send, a handler check and the sync
/// registry (built by `load_account_address_registry` from this same rule)
/// agree.
pub(crate) async fn owned_addresses_for(
    store: &Store,
    account_id: &AccountId,
) -> std::result::Result<mxr_core::types::OwnedAddresses, sqlx::Error> {
    owned_addresses_after_change(store, account_id, None, None).await
}

/// The owned set an alias add or remove would produce, read from committed
/// store data and changing nothing. `added` and `removed` match the stored
/// spelling exactly, as the address row's delete does. With neither set, this
/// is `owned_addresses_for`.
pub(crate) async fn owned_addresses_after_change(
    store: &Store,
    account_id: &AccountId,
    added: Option<&str>,
    removed: Option<&str>,
) -> std::result::Result<mxr_core::types::OwnedAddresses, sqlx::Error> {
    let primary = store
        .get_account(account_id)
        .await?
        .map(|account| account.email);
    let mut aliases: Vec<String> = store
        .list_account_addresses(account_id)
        .await?
        .into_iter()
        .map(|address| address.email)
        .filter(|email| Some(email.as_str()) != removed)
        .collect();
    aliases.extend(added.map(str::to_string));
    Ok(mxr_core::types::OwnedAddresses::new(
        primary.as_deref(),
        aliases.iter().map(String::as_str),
    ))
}

/// A stable fingerprint of an account's owned set, for cache keys whose
/// content depends on which addresses the account owns. Case and alias order
/// do not matter; membership and the primary do. The prompts mark the primary,
/// so a primary change must miss too.
pub(crate) fn owned_addresses_revision(owned: &mxr_core::types::OwnedAddresses) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let mut update = |value: &str| {
        hasher.update(value.len().to_string().as_bytes());
        hasher.update(b":");
        hasher.update(value.as_bytes());
    };
    update(&owned.primary().unwrap_or_default().to_ascii_lowercase());
    let mut addresses: Vec<String> = owned.iter().map(str::to_ascii_lowercase).collect();
    addresses.sort();
    for address in &addresses {
        update(address);
    }
    base16ct::lower::encode_string(&hasher.finalize())
}

/// Serialises registry rebuilds. Without it, a rebuild that read the store
/// before an address change could publish after the rebuild that change
/// triggered, and sync would classify with the older set.
static REGISTRY_REBUILD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Replace sync's registry with every account's set from `owned_addresses_for`.
/// Disabled accounts are included: their stored mail still needs its direction
/// classified as theirs.
///
/// A failed read marks the registry stale. That happens under the rebuild
/// mutex, so a later successful rebuild cannot be overwritten by this failure.
pub(crate) async fn load_account_address_registry(
    store: &Store,
    registry: &mxr_core::types::InMemoryAccountAddressLookup,
) -> std::result::Result<(), sqlx::Error> {
    let _rebuild = REGISTRY_REBUILD.lock().await;
    match owned_sets_by_account(store).await {
        Ok(sets) => {
            registry.replace(sets);
            Ok(())
        }
        Err(err) => {
            registry.mark_stale();
            Err(err)
        }
    }
}

/// Accounts whose owned set differs between two snapshots, including accounts
/// that appear in only one of them.
pub(crate) fn accounts_with_changed_addresses(
    before: &[(AccountId, mxr_core::types::OwnedAddresses)],
    after: &[(AccountId, mxr_core::types::OwnedAddresses)],
) -> Vec<AccountId> {
    let before: std::collections::HashMap<&AccountId, &mxr_core::types::OwnedAddresses> =
        before.iter().map(|(id, owned)| (id, owned)).collect();
    let after: std::collections::HashMap<&AccountId, &mxr_core::types::OwnedAddresses> =
        after.iter().map(|(id, owned)| (id, owned)).collect();
    let mut changed: Vec<AccountId> = before
        .iter()
        .filter(|(id, owned)| after.get(*id) != Some(owned))
        .map(|(id, _)| (*id).clone())
        .collect();
    changed.extend(
        after
            .keys()
            .filter(|id| !before.contains_key(*id))
            .map(|id| (*id).clone()),
    );
    changed
}

pub(crate) async fn owned_sets_by_account(
    store: &Store,
) -> std::result::Result<Vec<(AccountId, mxr_core::types::OwnedAddresses)>, sqlx::Error> {
    let mut sets = Vec::new();
    for account in store.list_all_accounts().await? {
        let owned = owned_addresses_for(store, &account.id).await?;
        sets.push((account.id, owned));
    }
    Ok(sets)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn open_search_index_records_new_index_and_flags_old_one_as_stale() {
        let dir = tempfile::tempdir().unwrap();
        let index_path = dir.path().join("search_index");
        std::fs::create_dir_all(&index_path).unwrap();
        let store = Store::in_memory().await.unwrap();

        let opened = open_search_index(&index_path, &store).await.unwrap();
        assert!(opened.stale_content_path.is_none());
        assert!(mxr_search::lexical_content_is_current(&index_path));
        drop(opened);

        std::fs::remove_file(dir.path().join("search_index.content-version")).unwrap();
        let opened = open_search_index(&index_path, &store).await.unwrap();
        assert_eq!(opened.stale_content_path, Some(index_path.clone()));
        assert!(!mxr_search::lexical_content_is_current(&index_path));
    }

    use super::*;

    #[test]
    fn a_config_change_saves_the_file_as_written_and_keeps_env_overrides_running() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let config_dir = temp_dir.path().join("config");
        let data_dir = temp_dir.path().join("data");
        let socket_path = temp_dir.path().join("mxr.sock");
        std::fs::create_dir_all(&config_dir).expect("config dir");
        let config_path = config_dir.join("config.toml");
        std::fs::write(&config_path, "[general]\neditor = \"file-editor\"\n").expect("config");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");

        temp_env::with_vars(
            [
                ("MXR_CONFIG_DIR", Some(config_dir.as_os_str())),
                ("MXR_DATA_DIR", Some(data_dir.as_os_str())),
                ("MXR_SOCKET_PATH", Some(socket_path.as_os_str())),
                ("MXR_EDITOR", Some(std::ffi::OsStr::new("env-editor"))),
            ],
            || {
                runtime.block_on(async {
                    let state = AppState::in_memory_without_accounts().await.expect("state");
                    let installed = state
                        .mutate_config(|config| config.general.sync_interval = 120)
                        .await
                        .expect("config change");

                    assert_eq!(installed.general.editor.as_deref(), Some("env-editor"));
                    assert_eq!(
                        state.config.read().general.editor.as_deref(),
                        Some("env-editor")
                    );
                    let written =
                        mxr_config::load_config_file_as_written(&config_path).expect("config");
                    assert_eq!(written.general.editor.as_deref(), Some("file-editor"));
                    assert_eq!(written.general.sync_interval, 120);
                });
            },
        );
    }

    #[tokio::test]
    async fn unknown_directions_written_while_stale_are_repaired_once_the_registry_recovers() {
        use crate::test_fixtures::TestEnvelopeBuilder;
        use mxr_core::types::MessageDirection;
        let state = AppState::in_memory().await.unwrap();
        let account_id = state.default_account_id();
        let alias = "repair-alias@example.com";
        state
            .store
            .add_account_address(&account_id, alias, false)
            .await
            .unwrap();
        state.refresh_account_addresses().await;

        let envelope = TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("unknown-direction")
            .sender_address("Me", alias)
            .build();
        state
            .store
            .upsert_envelope_with_direction(&envelope, MessageDirection::Unknown)
            .await
            .unwrap();
        let direction = |state: &AppState| {
            let id = envelope.id.as_str();
            let store = state.store.clone();
            async move {
                sqlx::query_scalar::<_, String>("SELECT direction FROM messages WHERE id = ?")
                    .bind(id)
                    .fetch_one(store.reader())
                    .await
                    .unwrap()
            }
        };

        assert!(state.ensure_account_addresses_current().await);
        assert_eq!(direction(&state).await, "unknown");

        sqlx::query("ALTER TABLE account_addresses RENAME TO account_addresses_off")
            .execute(state.store.writer())
            .await
            .unwrap();
        state.refresh_account_addresses().await;
        sqlx::query("ALTER TABLE account_addresses_off RENAME TO account_addresses")
            .execute(state.store.writer())
            .await
            .unwrap();
        state.refresh_account_addresses().await;
        assert!(state.account_addresses.is_loaded());

        assert!(state.ensure_account_addresses_current().await);
        assert_eq!(direction(&state).await, "outbound");
    }

    #[tokio::test]
    async fn attachment_materialization_serializes_same_attachment_and_prunes_idle_keys() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let message_id = mxr_core::MessageId::new();
        let attachment_id = mxr_core::AttachmentId::new();
        let first = state
            .acquire_attachment_materialization(&message_id, &attachment_id)
            .await;
        let state_ref = Arc::clone(&state);
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let second = tokio::spawn(async move {
            let _ = started.send(());
            state_ref
                .acquire_attachment_materialization(&message_id, &attachment_id)
                .await
        });
        started_rx.await.expect("second acquisition started");
        tokio::task::yield_now().await;
        assert!(!second.is_finished(), "second download waits for the first");
        drop(first);
        let second = second.await.expect("second acquisition completes");
        drop(second);

        let other_message = mxr_core::MessageId::new();
        let other_attachment = mxr_core::AttachmentId::new();
        let _other = state
            .acquire_attachment_materialization(&other_message, &other_attachment)
            .await;
        assert_eq!(state.attachment_materialization_locks.lock().len(), 1);
    }

    #[tokio::test]
    async fn startup_reuses_a_provider_less_account_stored_under_its_existing_id() {
        let store = Arc::new(Store::in_memory().await.unwrap());
        let existing = mxr_core::Account {
            id: AccountId::from_provider_id("account", "bk@work.example"),
            name: "Work".into(),
            email: "bk@work.example".into(),
            sync_backend: None,
            send_backend: None,
            enabled: true,
        };
        store.insert_account(&existing).await.unwrap();
        let before = store.list_account_identity_slots().await.unwrap();
        assert_eq!(before[0].tag.as_deref(), Some("W"));

        let mut config = mxr_config::MxrConfig::default();
        config.accounts.insert(
            "work".into(),
            mxr_config::AccountConfig {
                name: "Work".into(),
                email: "bk@work.example".into(),
                enabled: true,
                sync: None,
                send: None,
                color: None,
                tag: None,
            },
        );
        AppState::create_providers_from_config(&config, &store)
            .await
            .unwrap();

        let rows = store.list_account_identity_slots().await.unwrap();
        assert_eq!(rows.len(), 1, "startup must not add a second row");
        assert_eq!(rows[0].account_id, existing.id);
        assert_eq!(rows[0].color, before[0].color);
        assert_eq!(rows[0].tag.as_deref(), Some("W"));
    }

    fn imap_smtp_config(default_account: &str) -> mxr_config::MxrConfig {
        mxr_config::load_config_from_str(&format!(
            r#"
[general]
default_account = "{default_account}"

[accounts.personal]
name = "Personal"
email = "me@example.com"

[accounts.personal.sync]
type = "imap"
host = "imap.example.com"
port = 993
username = "me@example.com"
password_ref = "keyring:test-imap"
auth_required = false
use_tls = true

[accounts.personal.send]
type = "smtp"
host = "smtp.example.com"
port = 587
username = "me@example.com"
password_ref = "keyring:test-smtp"
auth_required = false
use_tls = true

[accounts.work]
name = "Work"
email = "me@corp.com"

[accounts.work.sync]
type = "imap"
host = "imap.corp.com"
port = 993
username = "me@corp.com"
password_ref = "keyring:test-work-imap"
auth_required = false
use_tls = true
"#
        ))
        .expect("parse config")
    }

    /// The provider counts down what is left; the run's denominator is that
    /// plus what it has already stored. A run that resumes part-way through a
    /// backfill therefore reports a total that matches its own `current`
    /// instead of the whole mailbox.
    #[tokio::test]
    async fn sync_progress_totals_add_the_remaining_count_to_what_is_stored() {
        let state = AppState::in_memory().await.expect("state");
        let account_id = AccountId::new();

        state.record_sync_remaining(&account_id, 250);
        state.record_sync_progress(&account_id, 0, "Fetched 100 messages".to_string());
        state.record_sync_progress(&account_id, 100, "Stored 100 messages".to_string());
        let after_first_page = state.sync_progress(&account_id).expect("progress");
        assert_eq!(after_first_page.current, 100);
        assert_eq!(after_first_page.total, Some(250));

        state.record_sync_remaining(&account_id, 150);
        state.record_sync_progress(&account_id, 150, "Stored 150 messages".to_string());
        let after_second_page = state.sync_progress(&account_id).expect("progress");
        assert_eq!(after_second_page.current, 250);
        assert_eq!(after_second_page.total, Some(250));

        state.reset_sync_progress(&account_id);
        assert_eq!(
            state.sync_progress(&account_id).expect("progress").total,
            None
        );
    }

    /// The other side of that guard: a backfill whose last page carries the
    /// remainder still ends on a full, meaningful denominator.
    #[tokio::test]
    async fn a_backfill_ending_with_nothing_left_keeps_its_denominator() {
        let state = AppState::in_memory().await.expect("state");
        let account_id = AccountId::new();

        state.record_sync_remaining(&account_id, 100);
        state.record_sync_progress(&account_id, 100, "Stored 100 messages".to_string());
        state.record_sync_remaining(&account_id, 0);
        state.record_sync_progress(&account_id, 0, "Fetched 0 messages".to_string());

        let progress = state.sync_progress(&account_id).expect("progress");
        assert_eq!(progress.current, 100);
        assert_eq!(progress.total, Some(100));
    }

    #[tokio::test]
    async fn create_providers_from_config_supports_imap_and_smtp() {
        let store = Arc::new(Store::in_memory().await.expect("store"));
        let config = imap_smtp_config("personal");

        let setup = AppState::create_providers_from_config(&config, &store)
            .await
            .expect("provider setup");

        assert_eq!(setup.providers.len(), 2);
        assert_eq!(setup.send_providers.len(), 1);
        assert_eq!(
            setup
                .default_provider
                .as_ref()
                .expect("default provider")
                .account_id()
                .as_str()
                .len(),
            36
        );
        assert_eq!(
            setup
                .default_send_provider
                .as_ref()
                .expect("default send provider")
                .name(),
            "smtp"
        );

        let accounts = store.list_accounts().await.expect("list accounts");
        assert_eq!(accounts.len(), 2);
        assert!(accounts.iter().any(|account| {
            account
                .sync_backend
                .as_ref()
                .map(|backend| &backend.provider_kind)
                == Some(&ProviderKind::Imap)
        }));
    }

    #[tokio::test]
    async fn create_providers_survives_unreadable_credential() {
        let store = Arc::new(Store::in_memory().await.expect("store"));
        let config = mxr_config::load_config_from_str(
            r#"
[general]
default_account = "good"

[accounts.good]
name = "Good"
email = "good@example.com"

[accounts.good.sync]
type = "fake"

[accounts.broken]
name = "Broken"
email = "broken@corp.com"

[accounts.broken.sync]
type = "imap"
host = "imap.corp.com"
port = 993
username = "broken@corp.com"
password_ref = "keyring:definitely-absent-secret"
auth_required = true
use_tls = true
"#,
        )
        .expect("parse config");

        let setup = AppState::create_providers_from_config(&config, &store)
            .await
            .expect("daemon boots despite an unreadable credential");

        assert_eq!(
            setup.providers.len(),
            2,
            "both accounts get a sync provider"
        );
        assert!(
            setup.default_provider.is_some(),
            "the healthy account remains the default provider"
        );
    }

    #[tokio::test]
    async fn create_providers_from_config_skips_disabled_accounts() {
        let store = Arc::new(Store::in_memory().await.expect("store"));
        let mut config = imap_smtp_config("personal");
        config
            .accounts
            .get_mut("personal")
            .expect("personal account")
            .enabled = false;

        let setup = AppState::create_providers_from_config(&config, &store)
            .await
            .expect("provider setup");

        assert_eq!(setup.providers.len(), 1);
        let default_account = store
            .get_account(
                setup
                    .default_provider
                    .as_ref()
                    .expect("fallback default provider")
                    .account_id(),
            )
            .await
            .expect("account fetch")
            .expect("stored account");
        assert_eq!(default_account.name, "Work");

        let disabled_account_id = AccountId::from_provider_id("imap", "me@example.com");
        let disabled_account = store
            .get_account(&disabled_account_id)
            .await
            .expect("account fetch")
            .expect("disabled account row");
        assert!(!disabled_account.enabled);
        assert_eq!(store.list_accounts().await.expect("list accounts").len(), 1);
    }

    #[tokio::test]
    async fn explicit_send_provider_lookup_does_not_fallback_to_default() {
        let (state, _) = AppState::in_memory_with_fake()
            .await
            .expect("state with default send provider");
        let other_account_id = AccountId::new();

        assert!(state.get_send_provider(None).is_some());
        assert!(state.get_send_provider(Some(&other_account_id)).is_none());
        assert!(state.send_provider_for_account(&other_account_id).is_err());
    }

    #[test]
    fn relationship_llm_features_block_nonlocal_base_without_privacy_opt_in() {
        let mut llm = mxr_config::LlmConfig {
            enabled: true,
            base_url: "https://api.openai.com/v1".to_string(),
            ..mxr_config::LlmConfig::default()
        };

        let runtime = build_llm_runtime(&llm);

        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::RelationshipSummary)
            .is_some());
        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::Commitments)
            .is_some());
        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::Asks)
            .is_some());
        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::Briefing)
            .is_some());
        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::ArchiveAsk)
            .is_some());
        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::DraftAssist)
            .is_none());

        llm.allow_cloud_relationship_data = true;
        let runtime = build_llm_runtime(&llm);

        assert!(runtime
            .feature_block_reason(mxr_llm::LlmFeature::RelationshipSummary)
            .is_none());
    }

    #[test]
    fn asks_override_isolates_asks_from_commitments_and_falls_back_when_unset() {
        let mut llm = mxr_config::LlmConfig {
            enabled: true,
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-6-luna".to_string(),
            allow_cloud_relationship_data: false,
            ..mxr_config::LlmConfig::default()
        };
        llm.overrides.commitments = Some(mxr_config::LlmOverrideConfig {
            base_url: Some("http://127.0.0.1:11435/v1".to_string()),
            model: Some("commitments-model".to_string()),
            ..Default::default()
        });

        let inherited = build_llm_runtime(&llm);
        assert_eq!(
            inherited
                .for_feature(mxr_llm::LlmFeature::Asks)
                .pin()
                .model_name(),
            "commitments-model"
        );
        assert_eq!(
            inherited
                .for_feature(mxr_llm::LlmFeature::Commitments)
                .pin()
                .model_name(),
            "commitments-model"
        );

        llm.overrides.asks = Some(mxr_config::LlmOverrideConfig {
            base_url: Some("http://127.0.0.1:11434/v1".to_string()),
            model: Some("mxr-asks".to_string()),
            api_key_env: Some(String::new()),
            context_window: Some(1024),
            ..Default::default()
        });
        llm.overrides.commitments = None;

        let isolated = build_llm_runtime(&llm);
        assert_eq!(
            isolated
                .for_feature(mxr_llm::LlmFeature::Asks)
                .pin()
                .model_name(),
            "mxr-asks"
        );
        assert_eq!(
            isolated
                .for_feature(mxr_llm::LlmFeature::Commitments)
                .pin()
                .model_name(),
            "gpt-6-luna"
        );
        assert!(isolated
            .feature_block_reason(mxr_llm::LlmFeature::Asks)
            .is_none());
        assert!(isolated
            .feature_block_reason(mxr_llm::LlmFeature::Commitments)
            .is_some());
    }

    async fn sync_in_progress(state: &AppState, account_id: &AccountId) -> bool {
        state
            .store
            .get_sync_runtime_status(account_id)
            .await
            .expect("read sync runtime status")
            .expect("sync status row")
            .sync_in_progress
    }

    async fn mark_syncing(state: &AppState, account_id: &AccountId) {
        state
            .store
            .upsert_sync_runtime_status(
                account_id,
                &mxr_store::SyncRuntimeStatusUpdate {
                    sync_in_progress: Some(true),
                    ..Default::default()
                },
            )
            .await
            .expect("mark the account syncing");
    }

    /// A claim whose task died leaves `sync_in_progress = true` behind and its
    /// cleanup runs later — by which time the next client can already have
    /// been acked and marked the account busy itself. The interleaving is
    /// driven by hand rather than raced: the claim is handed off so its own
    /// `Drop` stays out of the way, and the cleanup is called with the
    /// generation that claim carried.
    #[tokio::test]
    async fn a_late_cleanup_does_not_clear_a_newer_claim_s_in_progress_flag() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let account_id = state.default_provider().account_id().clone();

        let mut abandoned = AppState::claim_background_sync(&state, &account_id)
            .expect("the account starts unclaimed");
        let abandoned_generation = abandoned.generation;
        abandoned.mark_handed_off();
        drop(abandoned);

        let _next = AppState::claim_background_sync(&state, &account_id)
            .expect("the account is free once the first claim goes");
        mark_syncing(&state, &account_id).await;

        state
            .clear_abandoned_background_sync(&account_id, abandoned_generation)
            .await;

        assert!(
            sync_in_progress(&state, &account_id).await,
            "a dead claim's cleanup must not clear the flag a newer claim wrote"
        );
    }

    /// The other half: nothing but this cleanup can clear the flag an
    /// abandoned claim left, and the run entry it was stamped in is dropped
    /// the moment the account goes idle — a later milestone recreates it with
    /// no claim in it at all.
    #[tokio::test]
    async fn an_abandoned_claim_still_clears_the_flag_it_left_behind() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let account_id = state.default_provider().account_id().clone();

        let mut abandoned = AppState::claim_background_sync(&state, &account_id)
            .expect("the account starts unclaimed");
        let abandoned_generation = abandoned.generation;
        abandoned.mark_handed_off();
        drop(abandoned);
        mark_syncing(&state, &account_id).await;
        state.record_sync_progress(&account_id, 1, "stored a page".to_string());

        state
            .clear_abandoned_background_sync(&account_id, abandoned_generation)
            .await;

        assert!(
            !sync_in_progress(&state, &account_id).await,
            "with no later claim the account must not stay marked syncing"
        );
    }

    /// The repair on the far side of the clearing write: a claim taken while
    /// that write was in flight wrote its `true` first, so the row would be
    /// left idle for a sync about to run. Set up by hand rather than raced —
    /// this is the state as of the moment the write returns.
    #[tokio::test]
    async fn a_claim_taken_during_the_clearing_write_is_restored_to_busy() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let account_id = state.default_provider().account_id().clone();

        let mut abandoned = AppState::claim_background_sync(&state, &account_id)
            .expect("the account starts unclaimed");
        let abandoned_generation = abandoned.generation;
        abandoned.mark_handed_off();
        drop(abandoned);

        let _next = AppState::claim_background_sync(&state, &account_id)
            .expect("the account is free once the first claim goes");
        state.write_sync_in_progress(&account_id, false).await;

        state
            .restore_busy_if_superseded(&account_id, abandoned_generation)
            .await;

        assert!(
            sync_in_progress(&state, &account_id).await,
            "the claim that came later has to win with busy"
        );
    }

    #[tokio::test]
    async fn runtime_shutdown_aborts_a_registered_task_at_its_deadline() {
        let state = AppState::in_memory().await.expect("state");
        let (drop_tx, drop_rx) = tokio::sync::oneshot::channel::<()>();
        state.register_bridge_loop(tokio::spawn(async move {
            let _drop_signal = drop_tx;
            std::future::pending::<()>().await;
        }));

        tokio::time::timeout(
            Duration::from_secs(2),
            state.shutdown_runtime_tasks(Duration::from_millis(100)),
        )
        .await
        .expect("shutdown should respect its bounded deadline");
        tokio::time::timeout(Duration::from_secs(1), drop_rx)
            .await
            .expect("unfinished owned task should be aborted")
            .expect_err("pending task must be cancelled, not completed");
    }
}

#[cfg(test)]
mod wrapped_cache_generation_tests {
    use super::*;

    #[tokio::test]
    async fn only_the_checked_summary_is_renewed() {
        let state = AppState::in_memory().await.unwrap();
        let key = WrappedCacheKey {
            account_id: None,
            label: "2026".into(),
        };
        let summary = state
            .store
            .wrapped_summary(None, 0, 1, "2026")
            .await
            .unwrap();
        let generation = state.wrapped_cache_generation();
        state.wrapped_cache_put(key.clone(), Arc::new(summary.clone()), generation);
        let checked = state.wrapped_cache_get(&key).unwrap();
        state.wrapped_cache_put(key.clone(), Arc::new(summary), generation);
        let end = chrono::Utc::now();

        assert!(
            !state.wrapped_cache_renew(&key, &checked, end),
            "an entry replaced since the check is not renewed"
        );
        let current = state.wrapped_cache_get(&key).unwrap();
        assert!(state.wrapped_cache_renew(&key, &current, end));
        assert_eq!(state.wrapped_cache_get(&key).unwrap().window_end, end);
    }

    #[tokio::test]
    async fn a_summary_computed_before_a_clear_is_not_cached() {
        let state = AppState::in_memory().await.unwrap();
        let key = WrappedCacheKey {
            account_id: None,
            label: "2026".into(),
        };
        let stale = state.wrapped_cache_generation();
        let summary = state
            .store
            .wrapped_summary(None, 0, 1, "2026")
            .await
            .unwrap();

        state.wrapped_cache_clear();
        state.wrapped_cache_put(key.clone(), Arc::new(summary.clone()), stale);
        assert!(state.wrapped_cache_get(&key).is_none());

        let current = state.wrapped_cache_generation();
        state.wrapped_cache_put(key.clone(), Arc::new(summary), current);
        assert!(state.wrapped_cache_get(&key).is_some());
    }
}

#[cfg(test)]
mod llm_fallback_tests {
    use super::llm_fallback;

    #[test]
    fn a_fallback_model_mxr_cannot_route_is_refused() {
        let config = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: "gemma4:latest".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let error = llm_fallback(&config).unwrap_err();
        assert!(
            error.contains("`gemma4:latest` is not a hosted model mxr can route"),
            "{error}"
        );
    }

    #[test]
    fn fallback_endpoints_can_run_behind_hosted_fallback_or_on_their_own() {
        let chained = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: "gpt-6-luna".to_string(),
                context_window: None,
                endpoints: vec![mxr_config::LlmFallbackEndpointConfig {
                    base_url: "https://ollama.example/v1".to_string(),
                    model: "gemma4:latest".to_string(),
                    api_key_env: String::new(),
                    context_window: Some(32_768),
                }],
            }),
            ..Default::default()
        };
        let parsed = llm_fallback(&chained).unwrap().unwrap();
        assert_eq!(parsed.routes.len(), 2);
        assert_eq!(parsed.endpoints.len(), 1);
        assert_eq!(parsed.endpoints[0].base_url, "https://ollama.example/v1");
        assert_eq!(parsed.endpoints[0].model, "gemma4:latest");

        let endpoints_only = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: String::new(),
                context_window: None,
                endpoints: vec![mxr_config::LlmFallbackEndpointConfig {
                    base_url: "http://127.0.0.1:11434/v1".to_string(),
                    model: "gemma4:latest".to_string(),
                    api_key_env: String::new(),
                    context_window: None,
                }],
            }),
            ..Default::default()
        };
        let parsed = llm_fallback(&endpoints_only).unwrap().unwrap();
        assert!(parsed.routes.is_empty());
        assert_eq!(parsed.endpoints.len(), 1);
    }

    #[test]
    fn invalid_fallback_endpoint_entries_are_refused() {
        let bad_url = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: "gpt-6-luna".to_string(),
                context_window: None,
                endpoints: vec![mxr_config::LlmFallbackEndpointConfig {
                    base_url: "ollama.example/v1".to_string(),
                    model: "gemma4:latest".to_string(),
                    api_key_env: String::new(),
                    context_window: None,
                }],
            }),
            ..Default::default()
        };
        assert!(llm_fallback(&bad_url)
            .unwrap_err()
            .contains("must start with http:// or https://"));

        let bad_model = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: "gpt-6-luna".to_string(),
                context_window: None,
                endpoints: vec![mxr_config::LlmFallbackEndpointConfig {
                    base_url: "https://ollama.example/v1".to_string(),
                    model: String::new(),
                    api_key_env: String::new(),
                    context_window: None,
                }],
            }),
            ..Default::default()
        };
        assert!(llm_fallback(&bad_model)
            .unwrap_err()
            .contains("llm.fallback.endpoints[0].model is empty"));

        let zero_window = mxr_config::LlmConfig {
            fallback: Some(mxr_config::LlmFallbackConfig {
                model: "gpt-6-luna".to_string(),
                context_window: None,
                endpoints: vec![mxr_config::LlmFallbackEndpointConfig {
                    base_url: "https://ollama.example/v1".to_string(),
                    model: "gemma4:latest".to_string(),
                    api_key_env: String::new(),
                    context_window: Some(0),
                }],
            }),
            ..Default::default()
        };
        assert!(llm_fallback(&zero_window)
            .unwrap_err()
            .contains("context_window is 0"));
    }
}
