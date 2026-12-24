//! A model served through more than one provider: the vendor's own API
//! first (Anthropic's or OpenAI's), OpenRouter when that isn't working.
//! With `[llm.fallback]`, the user's own endpoint (`llm.base_url`) comes
//! first and the hosted model's routes stand behind it.
//!
//! Which provider is "not working" comes from [`RouteHealth`], shared by
//! every caller, so a batch of background work makes one failed attempt
//! instead of one per item.

use crate::anthropic::{AnthropicClient, ANTHROPIC_BASE_URL};
use crate::background::PROBE_TIMEOUT;
use crate::endpoint::is_loopback_endpoint;
use crate::failure::{AttemptError, ErrorClass};
use crate::health::{Admission, RouteFailure, RouteHealth, RouteState, RouteView, Ticket};
use crate::route::{
    is_claude_model, is_openai_model, openai_tools_need_no_reasoning, ApiKey, ApiKeySource,
    EndpointRoute, Route, RouteKey, RouteProvider,
};
use crate::{
    CallKind, CompletionRequest, CompletionResponse, LlmCapabilities, LlmError, LlmProvider,
    LogprobCompletion, OpenAiCompatibleConfig, OpenAiCompatibleProvider, TextCallback,
    ToolChatRequest, ToolChatResponse,
};
use async_trait::async_trait;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub(crate) const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub(crate) const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

/// Room for adaptive thinking on top of the answer a caller asked for:
/// thinking tokens count against `max_tokens`, and a budget sized for the
/// answer alone can be spent before the first word.
const THINKING_HEADROOM: u32 = 2048;
const FALLBACK_ANSWER_TOKENS: u32 = 1024;
const MAX_OUTPUT_TOKENS: u32 = 64_000;

/// The token cap for a hosted reasoning model: the answer's budget plus room
/// for the thinking it does first, so the answer isn't cut off.
pub(crate) fn with_thinking_headroom(max_tokens: Option<u32>) -> u32 {
    max_tokens
        .unwrap_or(FALLBACK_ANSWER_TOKENS)
        .saturating_add(THINKING_HEADROOM)
        .min(MAX_OUTPUT_TOKENS)
}

/// Background calls spend at most this share of their budget on attempts,
/// so a slow route is recorded as failed (and skipped from then on) before
/// the caller's own timeout cuts the call off without a verdict.
const BACKGROUND_BUDGET_SHARE: f64 = 0.9;

pub struct EndpointTargetConfig {
    pub config: OpenAiCompatibleConfig,
    pub api_key_env: String,
}

pub struct RoutedProviderConfig {
    pub model: String,
    pub routes: Vec<Route>,
    pub context_window: u32,
    pub endpoint: Option<OpenAiCompatibleConfig>,
    pub endpoint_api_key_env: String,
    pub fallback_endpoints: Vec<EndpointTargetConfig>,
    pub request_timeout: Duration,
    pub keys: Arc<dyn ApiKeySource>,
    pub health: RouteHealth,
    pub anthropic_base_url: String,
    pub openai_base_url: String,
    pub openrouter_base_url: String,
}

impl RoutedProviderConfig {
    pub fn new(
        model: String,
        routes: Vec<Route>,
        context_window: u32,
        request_timeout: Duration,
        keys: Arc<dyn ApiKeySource>,
        health: RouteHealth,
    ) -> Self {
        Self {
            model,
            routes,
            context_window,
            endpoint: None,
            endpoint_api_key_env: String::new(),
            fallback_endpoints: Vec::new(),
            request_timeout,
            keys,
            health,
            anthropic_base_url: ANTHROPIC_BASE_URL.to_string(),
            openai_base_url: OPENAI_BASE_URL.to_string(),
            openrouter_base_url: OPENROUTER_BASE_URL.to_string(),
        }
    }
}

pub struct RoutedProvider {
    model: String,
    routes: Vec<Route>,
    context_window: u32,
    endpoint: Option<EndpointLeg>,
    fallback_endpoints: Vec<EndpointLeg>,
    keys: Arc<dyn ApiKeySource>,
    health: RouteHealth,
    anthropic: AnthropicClient,
    openai: Option<OpenAiCompatibleProvider>,
    openrouter: Option<OpenAiCompatibleProvider>,
}

impl RoutedProvider {
    pub fn new(config: RoutedProviderConfig) -> Self {
        let client_for = |provider: RouteProvider, base_url: &str| {
            config
                .routes
                .iter()
                .find(|route| route.provider == provider)
                .map(|route| {
                    OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
                        base_url: base_url.to_string(),
                        api_key: None,
                        model: route.model.clone(),
                        context_window: config.context_window,
                        request_timeout: config.request_timeout,
                    })
                })
        };
        Self {
            anthropic: AnthropicClient::new(&config.anthropic_base_url, config.request_timeout),
            openai: client_for(RouteProvider::OpenAI, &config.openai_base_url)
                .map(|client| client.for_openai(openai_tools_need_no_reasoning(&config.model))),
            openrouter: client_for(RouteProvider::OpenRouter, &config.openrouter_base_url)
                .map(|client| client.for_openrouter(openai_tools_need_no_reasoning(&config.model))),
            endpoint: config
                .endpoint
                .map(|endpoint| EndpointLeg::new(endpoint, &config.endpoint_api_key_env)),
            fallback_endpoints: config
                .fallback_endpoints
                .into_iter()
                .map(|endpoint| EndpointLeg::new(endpoint.config, &endpoint.api_key_env))
                .collect(),
            model: config.model,
            routes: config.routes,
            context_window: config.context_window,
            keys: config.keys,
            health: config.health,
        }
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    pub fn endpoint(&self) -> Option<&EndpointRoute> {
        match &self.endpoint.as_ref()?.key {
            RouteKey::Endpoint(endpoint) => Some(endpoint),
            RouteKey::Hosted(_) => None,
        }
    }

    pub fn fallback_endpoints(&self) -> Vec<&EndpointRoute> {
        self.fallback_endpoints
            .iter()
            .filter_map(|leg| match &leg.key {
                RouteKey::Endpoint(endpoint) => Some(endpoint),
                RouteKey::Hosted(_) => None,
            })
            .collect()
    }

    /// The request as the routes want it. Claude 5.x and OpenAI's current
    /// models answer any non-default sampling parameter with HTTP 400, on
    /// either provider, so none is sent; and `max_tokens` leaves room for
    /// thinking.
    fn prepare(&self, req: CompletionRequest) -> CompletionRequest {
        if !is_claude_model(&self.model) && !is_openai_model(&self.model) {
            return req;
        }
        CompletionRequest {
            temperature: None,
            max_tokens: Some(with_thinking_headroom(req.max_tokens)),
            ..req
        }
    }

    async fn attempt<T, Fut>(
        &self,
        target: &Target<'_>,
        call: Fut,
        ticket: Ticket,
        model_of: fn(&mut T) -> &mut String,
    ) -> Attempt<T>
    where
        Fut: Future<Output = Result<T, AttemptError>>,
    {
        match call.await {
            Ok(mut response) => {
                ticket.succeeded();
                match target {
                    Target::Hosted(route, _) => {
                        let model = model_of(&mut response);
                        *model = answered_by(route.provider, model, &route.model);
                    }
                    Target::Endpoint(endpoint, _) => {
                        let model = model_of(&mut response);
                        if hosted_answer(model) {
                            *model = endpoint.client.model_name().to_string();
                        }
                    }
                }
                Attempt::Done(Ok(response))
            }
            Err(AttemptError {
                error,
                class: ErrorClass::Request,
            }) => {
                ticket.succeeded();
                Attempt::Done(Err(error))
            }
            Err(AttemptError {
                error,
                class: ErrorClass::Route(failure),
            }) => {
                ticket.failed(failure);
                Attempt::RouteFailed { error, failure }
            }
        }
    }

    async fn complete_on(
        &self,
        target: Target<'_>,
        req: &CompletionRequest,
        endpoint_req: &CompletionRequest,
        timeout: Option<Duration>,
    ) -> Result<CompletionResponse, AttemptError> {
        let (route, key) = match target {
            Target::Endpoint(endpoint, _) => {
                return endpoint
                    .client
                    .attempt(endpoint_req, endpoint.client.api_key.as_deref(), timeout)
                    .await
            }
            Target::Hosted(route, key) => (route, key),
        };
        match route.provider {
            RouteProvider::Anthropic => {
                self.anthropic
                    .complete(&key, &route.model, req, timeout)
                    .await
            }
            RouteProvider::OpenAI => match &self.openai {
                Some(openai) => openai.attempt(req, Some(key.expose()), timeout).await,
                None => Err(no_route(RouteProvider::OpenAI)),
            },
            RouteProvider::OpenRouter => match &self.openrouter {
                Some(openrouter) => openrouter.attempt(req, Some(key.expose()), timeout).await,
                None => Err(no_route(RouteProvider::OpenRouter)),
            },
        }
    }

    async fn chat_on(
        &self,
        target: Target<'_>,
        req: &ToolChatRequest,
        timeout: Option<Duration>,
    ) -> Result<ToolChatResponse, AttemptError> {
        let (route, key) = match target {
            Target::Endpoint(endpoint, _) => {
                return endpoint
                    .client
                    .chat_attempt(req, endpoint.client.api_key.as_deref(), timeout)
                    .await
            }
            Target::Hosted(route, key) => (route, key),
        };
        match route.provider {
            RouteProvider::Anthropic => self.anthropic.chat(&key, &route.model, req, timeout).await,
            RouteProvider::OpenAI => match &self.openai {
                Some(openai) => openai.chat_attempt(req, Some(key.expose()), timeout).await,
                None => Err(no_route(RouteProvider::OpenAI)),
            },
            RouteProvider::OpenRouter => match &self.openrouter {
                Some(openrouter) => {
                    openrouter
                        .chat_attempt(req, Some(key.expose()), timeout)
                        .await
                }
                None => Err(no_route(RouteProvider::OpenRouter)),
            },
        }
    }

    async fn complete_with_logprobs_on(
        &self,
        target: Target<'_>,
        req: &CompletionRequest,
        endpoint_req: &CompletionRequest,
        options: &crate::LogprobOptions,
        timeout: Option<Duration>,
    ) -> Result<LogprobCompletion, AttemptError> {
        let (route, key) = match target {
            Target::Endpoint(endpoint, _) => {
                let scoped = logprob_options_for_model(options, endpoint.client.model_name());
                return endpoint
                    .client
                    .attempt_with_logprobs(
                        endpoint_req,
                        endpoint.client.api_key.as_deref(),
                        timeout,
                        Some(&scoped),
                    )
                    .await;
            }
            Target::Hosted(route, key) => (route, key),
        };
        let scoped = logprob_options_for_model(options, &route.model);
        match route.provider {
            RouteProvider::Anthropic => self
                .anthropic
                .complete(&key, &route.model, req, timeout)
                .await
                .map(|response| LogprobCompletion {
                    response,
                    top_logprobs: Vec::new(),
                }),
            RouteProvider::OpenAI => match &self.openai {
                Some(openai) => {
                    openai
                        .attempt_with_logprobs(req, Some(key.expose()), timeout, Some(&scoped))
                        .await
                }
                None => Err(no_route(RouteProvider::OpenAI)),
            },
            RouteProvider::OpenRouter => match &self.openrouter {
                Some(openrouter) => {
                    openrouter
                        .attempt_with_logprobs(req, Some(key.expose()), timeout, Some(&scoped))
                        .await
                }
                None => Err(no_route(RouteProvider::OpenRouter)),
            },
        }
    }

    async fn run(
        &self,
        req: CompletionRequest,
        kind: CallKind,
    ) -> Result<CompletionResponse, LlmError> {
        let has_endpoint = self.endpoint.is_some() || !self.fallback_endpoints.is_empty();
        let endpoint_req = has_endpoint.then(|| req.clone());
        let req = self.prepare(req);
        let endpoint_req = endpoint_req.as_ref().unwrap_or(&req);
        self.run_routes(
            kind,
            |target, timeout| self.complete_on(target, &req, endpoint_req, timeout),
            |response: &mut CompletionResponse| &mut response.model,
        )
        .await
    }

    async fn run_with_logprobs(
        &self,
        req: CompletionRequest,
        options: crate::LogprobOptions,
        kind: CallKind,
    ) -> Result<LogprobCompletion, LlmError> {
        let has_endpoint = self.endpoint.is_some() || !self.fallback_endpoints.is_empty();
        let endpoint_req = has_endpoint.then(|| req.clone());
        let req = self.prepare(req);
        let endpoint_req = endpoint_req.as_ref().unwrap_or(&req);
        self.run_routes(
            kind,
            |target, timeout| {
                self.complete_with_logprobs_on(target, &req, endpoint_req, &options, timeout)
            },
            |completion: &mut LogprobCompletion| &mut completion.response.model,
        )
        .await
    }

    async fn chat_stream_on(
        &self,
        target: Target<'_>,
        req: &ToolChatRequest,
        timeout: Option<Duration>,
        on_text: TextCallback<'_>,
    ) -> Result<ToolChatResponse, AttemptError> {
        let (route, key) = match target {
            Target::Endpoint(endpoint, _) => {
                return endpoint
                    .client
                    .chat_stream_attempt(req, endpoint.client.api_key.as_deref(), timeout, on_text)
                    .await
            }
            Target::Hosted(route, key) => (route, key),
        };
        match route.provider {
            RouteProvider::Anthropic => {
                self.anthropic
                    .chat_stream(&key, &route.model, req, timeout, on_text)
                    .await
            }
            RouteProvider::OpenAI => match &self.openai {
                Some(openai) => {
                    openai
                        .chat_stream_attempt(req, Some(key.expose()), timeout, on_text)
                        .await
                }
                None => Err(no_route(RouteProvider::OpenAI)),
            },
            RouteProvider::OpenRouter => match &self.openrouter {
                Some(openrouter) => {
                    openrouter
                        .chat_stream_attempt(req, Some(key.expose()), timeout, on_text)
                        .await
                }
                None => Err(no_route(RouteProvider::OpenRouter)),
            },
        }
    }

    async fn run_chat_stream(
        &self,
        req: ToolChatRequest,
        kind: CallKind,
        on_text: TextCallback<'_>,
    ) -> Result<ToolChatResponse, LlmError> {
        self.run_routes(
            kind,
            |target, timeout| self.chat_stream_on(target, &req, timeout, on_text),
            |response: &mut ToolChatResponse| &mut response.model,
        )
        .await
    }

    async fn run_chat(
        &self,
        req: ToolChatRequest,
        kind: CallKind,
    ) -> Result<ToolChatResponse, LlmError> {
        self.run_routes(
            kind,
            |target, timeout| self.chat_on(target, &req, timeout),
            |response: &mut ToolChatResponse| &mut response.model,
        )
        .await
    }

    async fn run_routes<'a, T, F, Fut>(
        &'a self,
        kind: CallKind,
        call: F,
        model_of: fn(&mut T) -> &mut String,
    ) -> Result<T, LlmError>
    where
        F: Fn(Target<'a>, Option<Duration>) -> Fut,
        Fut: Future<Output = Result<T, AttemptError>>,
    {
        let started = Instant::now();
        let background_budget = match kind {
            CallKind::Foreground => None,
            CallKind::Background { budget } => Some(budget.mul_f64(BACKGROUND_BUDGET_SHARE)),
        };

        let targets = self.targets();
        if targets.is_empty() {
            return Err(LlmError::Other(no_key_message(&self.routes)));
        }
        let share = |index: usize| {
            background_budget.map(|total| {
                let remaining = total.saturating_sub(started.elapsed());
                let fallbacks = targets[index + 1..]
                    .iter()
                    .filter(|later| self.is_available(later))
                    .count();
                remaining / u32::try_from(fallbacks + 1).unwrap_or(1)
            })
        };

        let mut skipped: Vec<(Target<'a>, RouteView)> = Vec::new();
        let mut failed: Vec<(Target<'a>, RouteFailure)> = Vec::new();
        let mut last_error = None;
        for (index, target) in targets.iter().enumerate() {
            let ticket = match self.health.admit(target.key()) {
                Admission::Use(ticket) => ticket,
                Admission::Probe(ticket) => match target {
                    Target::Endpoint(endpoint, _) => {
                        match self.probe_endpoint(endpoint, ticket, share(index)).await {
                            ProbeOutcome::Up(ticket) => ticket,
                            ProbeOutcome::Down { error, failure } => {
                                failed.push((target.clone(), failure));
                                last_error = Some(error);
                                continue;
                            }
                        }
                    }
                    Target::Hosted(..) => ticket,
                },
                Admission::Skip(view) => {
                    skipped.push((target.clone(), view));
                    continue;
                }
            };
            match self
                .attempt(target, call(target.clone(), share(index)), ticket, model_of)
                .await
            {
                Attempt::Done(result) => return result,
                Attempt::RouteFailed { error, failure } => {
                    failed.push((target.clone(), failure));
                    last_error = Some(error);
                }
            }
        }

        if failed.is_empty() {
            let soonest = skipped
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, view))| view.retry_in)
                .map(|(index, (_, view))| (index, *view));
            let Some((index, view)) = soonest else {
                return Err(LlmError::Other(no_key_message(&self.routes)));
            };
            if matches!(kind, CallKind::Background { .. }) {
                return Err(LlmError::CircuitOpen {
                    retry_after_secs: view.retry_in.as_secs().max(1),
                });
            }
            let (target, _) = skipped.remove(index);
            let ticket = self.health.force(target.key());
            return match self
                .attempt(&target, call(target.clone(), None), ticket, model_of)
                .await
            {
                Attempt::Done(result) => result,
                Attempt::RouteFailed { failure, .. } => {
                    failed.push((target, failure));
                    Err(all_routes_out(&failed, &skipped))
                }
            };
        }

        if failed.len() + skipped.len() == 1 {
            if let Some(error) = last_error {
                return Err(error);
            }
        }
        Err(all_routes_out(&failed, &skipped))
    }

    fn targets(&self) -> Vec<Target<'_>> {
        self.endpoint
            .iter()
            .map(|endpoint| Target::Endpoint(endpoint, true))
            .chain(self.routes.iter().filter_map(|route| {
                Some(Target::Hosted(route, self.keys.api_key(route.provider)?))
            }))
            .chain(
                self.fallback_endpoints
                    .iter()
                    .map(|endpoint| Target::Endpoint(endpoint, false)),
            )
            .collect()
    }

    /// The user's endpoint is due a retry: ask whether it answers
    /// (`GET /models`) before spending the prompt on it, so an endpoint that
    /// is still asleep costs no request and this call moves straight on to
    /// the fallback.
    async fn probe_endpoint(
        &self,
        endpoint: &EndpointLeg,
        ticket: Ticket,
        share: Option<Duration>,
    ) -> ProbeOutcome {
        let timeout = share.map_or(PROBE_TIMEOUT, |share| share.min(PROBE_TIMEOUT));
        match endpoint.client.probe_attempt(timeout).await {
            Ok(()) => ProbeOutcome::Up(ticket),
            Err(AttemptError {
                error,
                class: ErrorClass::Route(failure),
            }) => {
                ticket.failed(failure);
                ProbeOutcome::Down { error, failure }
            }
            Err(AttemptError {
                class: ErrorClass::Request,
                ..
            }) => ProbeOutcome::Up(ticket),
        }
    }

    fn is_available(&self, target: &Target<'_>) -> bool {
        matches!(
            self.health.view(target.key()).state,
            RouteState::Ok | RouteState::Recovering
        )
    }
}

struct EndpointLeg {
    key: RouteKey,
    context_window: u32,
    client: OpenAiCompatibleProvider,
}

impl EndpointLeg {
    fn new(endpoint: OpenAiCompatibleConfig, api_key_env: &str) -> Self {
        Self {
            key: RouteKey::Endpoint(EndpointRoute::new(
                &endpoint.base_url,
                &endpoint.model,
                api_key_env,
            )),
            context_window: endpoint.context_window,
            client: OpenAiCompatibleProvider::new(endpoint),
        }
    }
}

#[derive(Clone)]
enum Target<'a> {
    Endpoint(&'a EndpointLeg, bool),
    Hosted(&'a Route, ApiKey),
}

impl<'a> Target<'a> {
    fn key(&self) -> RouteKey {
        match self {
            Self::Endpoint(endpoint, _) => endpoint.key.clone(),
            Self::Hosted(route, _) => RouteKey::Hosted((*route).clone()),
        }
    }

    fn name(&self) -> &'a str {
        match self {
            Self::Endpoint(_, true) => "base_url",
            Self::Endpoint(endpoint, false) => {
                endpoint.client.base_url().unwrap_or("fallback_endpoint")
            }
            Self::Hosted(route, _) => route.provider.key(),
        }
    }
}

enum ProbeOutcome {
    Up(Ticket),
    Down {
        error: LlmError,
        failure: RouteFailure,
    },
}

enum Attempt<T> {
    Done(Result<T, LlmError>),
    RouteFailed {
        error: LlmError,
        failure: RouteFailure,
    },
}

#[async_trait]
impl LlmProvider for RoutedProvider {
    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
        self.run(req, CallKind::Foreground).await
    }

    async fn complete_as(
        &self,
        req: CompletionRequest,
        kind: CallKind,
    ) -> Result<CompletionResponse, LlmError> {
        self.run(req, kind).await
    }

    async fn complete_with_logprobs_as(
        &self,
        req: CompletionRequest,
        options: crate::LogprobOptions,
        kind: CallKind,
    ) -> Result<LogprobCompletion, LlmError> {
        self.run_with_logprobs(req, options, kind).await
    }

    async fn chat_as(
        &self,
        req: ToolChatRequest,
        kind: CallKind,
    ) -> Result<ToolChatResponse, LlmError> {
        self.run_chat(req, kind).await
    }

    async fn chat_stream_as(
        &self,
        req: ToolChatRequest,
        kind: CallKind,
        on_text: TextCallback<'_>,
    ) -> Result<ToolChatResponse, LlmError> {
        self.run_chat_stream(req, kind, on_text).await
    }

    fn capabilities(&self) -> LlmCapabilities {
        let hosted = (!self.routes.is_empty()).then_some(self.context_window);
        let endpoints = self
            .endpoint
            .iter()
            .chain(&self.fallback_endpoints)
            .map(|endpoint| endpoint.context_window);
        LlmCapabilities {
            context_window: hosted
                .into_iter()
                .chain(endpoints)
                .min()
                .unwrap_or(self.context_window),
            supports_streaming: false,
        }
    }

    fn model_name(&self) -> &str {
        self.endpoint
            .as_ref()
            .map_or(&self.model, |endpoint| endpoint.client.model_name())
    }

    fn base_url(&self) -> Option<&str> {
        match &self.endpoint {
            Some(endpoint) if self.routes.is_empty() && self.fallback_endpoints.is_empty() => {
                endpoint.client.base_url()
            }
            _ => None,
        }
    }

    fn leaves_machine(&self) -> bool {
        !self.routes.is_empty()
            || self
                .endpoint
                .iter()
                .chain(&self.fallback_endpoints)
                .any(|endpoint| {
                    endpoint
                        .client
                        .base_url()
                        .is_some_and(|url| !is_loopback_endpoint(url))
                })
    }

    fn answer_tokens(&self, max_tokens: u32) -> u32 {
        let hosted = if !self.routes.is_empty()
            && (is_claude_model(&self.model) || is_openai_model(&self.model))
        {
            with_thinking_headroom(Some(max_tokens))
        } else {
            max_tokens
        };
        self.endpoint
            .iter()
            .chain(&self.fallback_endpoints)
            .map(|endpoint| endpoint.client.answer_tokens(max_tokens))
            .fold(hosted, u32::max)
    }

    fn answered_on_this_machine(&self, answered_model: &str) -> bool {
        if hosted_answer(answered_model) {
            return false;
        }
        let mut saw_loopback = false;
        let mut saw_remote = false;
        let mut loopback_matches = false;
        let mut remote_matches = false;
        for endpoint in self.endpoint.iter().chain(&self.fallback_endpoints) {
            let is_loopback = endpoint.client.base_url().is_some_and(is_loopback_endpoint);
            let matches = endpoint.client.model_name() == answered_model;
            if is_loopback {
                saw_loopback = true;
                loopback_matches |= matches;
            } else {
                saw_remote = true;
                remote_matches |= matches;
            }
        }
        if saw_loopback && !saw_remote {
            true
        } else if !saw_loopback {
            false
        } else {
            loopback_matches && !remote_matches
        }
    }

    fn tracks_route_health(&self) -> bool {
        true
    }

    fn background_retry_in(&self) -> Option<Duration> {
        let targets = self.targets();
        if targets.iter().any(|target| self.is_available(target)) {
            return None;
        }
        targets
            .iter()
            .map(|target| {
                self.health
                    .view(target.key())
                    .retry_in
                    .max(Duration::from_secs(1))
            })
            .min()
    }
}

/// Whether `model` is how [`answered_by`] labels a hosted route's answer.
/// The user's endpoint keeps the name it answered with, and model names
/// carry no spaces, so the endpoint's name never ends this way.
pub(crate) fn hosted_answer(model: &str) -> bool {
    [
        RouteProvider::Anthropic,
        RouteProvider::OpenAI,
        RouteProvider::OpenRouter,
    ]
    .iter()
    .any(|provider| {
        model
            .strip_suffix(provider.label())
            .is_some_and(|rest| rest.ends_with(" via "))
    })
}

/// What provenance shows: the model and the provider that answered.
fn answered_by(provider: RouteProvider, reported: &str, requested: &str) -> String {
    let model = if reported.trim().is_empty() {
        requested
    } else {
        reported
    };
    format!("{model} via {}", provider.label())
}

fn no_route(provider: RouteProvider) -> AttemptError {
    AttemptError::request(LlmError::Other(format!(
        "no {} route is configured for this model",
        provider.label()
    )))
}

fn no_key_message(routes: &[Route]) -> String {
    let providers: Vec<&str> = routes.iter().map(|route| route.provider.key()).collect();
    format!(
        "no API key for {}; store one with `mxr llm key set <provider>` or set {}",
        providers.join(" or "),
        routes
            .iter()
            .map(|route| route.provider.env_var())
            .collect::<Vec<_>>()
            .join(" or ")
    )
}

fn all_routes_out(
    failed: &[(Target<'_>, RouteFailure)],
    skipped: &[(Target<'_>, RouteView)],
) -> LlmError {
    let mut parts: Vec<(&str, String)> = Vec::new();
    for (target, failure) in failed {
        let reason = match failure {
            RouteFailure::Cooling { reason, .. } | RouteFailure::Broken { reason } => reason,
        };
        parts.push((target.name(), format!("failed ({reason})")));
    }
    for (target, view) in skipped {
        parts.push((target.name(), describe_view(view)));
    }
    let listed: Vec<String> = parts
        .into_iter()
        .map(|(name, state)| format!("{name}: {state}"))
        .collect();
    LlmError::Endpoint(format!("no LLM route is working ({})", listed.join("; ")))
}

fn describe_view(view: &RouteView) -> String {
    let reason = view
        .reason
        .map_or_else(String::new, |reason| format!(" ({reason})"));
    match view.state {
        RouteState::Ok => "ok".to_string(),
        RouteState::Cooling => format!("cooling for {}{reason}", format_wait(view.retry_in)),
        RouteState::Broken => format!("broken{reason}"),
        RouteState::Recovering => format!("waiting for a retry{reason}"),
        RouteState::Probing => format!("being retried by another request{reason}"),
    }
}

fn format_wait(wait: Duration) -> String {
    let secs = wait.as_secs();
    if secs >= 120 {
        format!("{}m", secs.div_ceil(60))
    } else {
        format!("{}s", secs.max(1))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteStatus {
    pub route: Route,
    pub key_present: bool,
    pub view: RouteView,
    pub next: bool,
}

pub fn route_statuses(
    routes: &[Route],
    keys: &dyn ApiKeySource,
    health: &RouteHealth,
) -> Vec<RouteStatus> {
    statuses_after(routes, keys, health, &mut false)
}

pub fn route_statuses_with_endpoints(
    routes: &[Route],
    fallback_endpoints: &[EndpointRoute],
    keys: &dyn ApiKeySource,
    health: &RouteHealth,
) -> (Vec<RouteStatus>, Vec<EndpointStatus>) {
    let mut found_next = false;
    let route_list = statuses_after(routes, keys, health, &mut found_next);
    let endpoints = endpoint_statuses_after(fallback_endpoints, health, &mut found_next);
    (route_list, endpoints)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointStatus {
    pub route: EndpointRoute,
    pub view: RouteView,
    pub next: bool,
}

pub fn chain_statuses(
    endpoint: &EndpointRoute,
    routes: &[Route],
    keys: &dyn ApiKeySource,
    health: &RouteHealth,
) -> (EndpointStatus, Vec<RouteStatus>) {
    let (primary, routes, _) = chain_statuses_with_endpoints(endpoint, routes, &[], keys, health);
    (primary, routes)
}

pub fn chain_statuses_with_endpoints(
    endpoint: &EndpointRoute,
    routes: &[Route],
    fallback_endpoints: &[EndpointRoute],
    keys: &dyn ApiKeySource,
    health: &RouteHealth,
) -> (EndpointStatus, Vec<RouteStatus>, Vec<EndpointStatus>) {
    let view = health.view(endpoint);
    let next = matches!(view.state, RouteState::Ok | RouteState::Recovering);
    let mut found_next = next;
    let primary = EndpointStatus {
        route: endpoint.clone(),
        view,
        next,
    };
    let hosted = statuses_after(routes, keys, health, &mut found_next);
    let trailing = endpoint_statuses_after(fallback_endpoints, health, &mut found_next);
    (primary, hosted, trailing)
}

fn endpoint_statuses_after(
    endpoints: &[EndpointRoute],
    health: &RouteHealth,
    found_next: &mut bool,
) -> Vec<EndpointStatus> {
    endpoints
        .iter()
        .map(|endpoint| {
            let view = health.view(endpoint);
            let usable = matches!(view.state, RouteState::Ok | RouteState::Recovering);
            let next = usable && !*found_next;
            *found_next |= next;
            EndpointStatus {
                route: endpoint.clone(),
                view,
                next,
            }
        })
        .collect()
}

fn statuses_after(
    routes: &[Route],
    keys: &dyn ApiKeySource,
    health: &RouteHealth,
    found_next: &mut bool,
) -> Vec<RouteStatus> {
    routes
        .iter()
        .map(|route| {
            let key_present = keys.api_key(route.provider).is_some();
            let view = health.view(route);
            let usable =
                key_present && matches!(view.state, RouteState::Ok | RouteState::Recovering);
            let next = usable && !*found_next;
            *found_next |= next;
            RouteStatus {
                route: route.clone(),
                key_present,
                view,
                next,
            }
        })
        .collect()
}

fn logprob_options_for_model(
    options: &crate::LogprobOptions,
    model: &str,
) -> crate::LogprobOptions {
    let lower = model.trim().to_ascii_lowercase();
    let tail = lower.rsplit('/').next().unwrap_or(&lower);
    let matches_asks = tail == "mxr-asks"
        || tail.starts_with("mxr-asks:")
        || tail.starts_with("mxr-asks-")
        || tail.starts_with("mxr-asks_");
    if matches_asks {
        options.clone()
    } else {
        crate::LogprobOptions {
            top_logprobs: options.top_logprobs,
            logit_bias: std::collections::BTreeMap::new(),
            post_sampling_probs: false,
        }
    }
}

#[cfg(test)]
mod logprob_scope_tests {
    use super::logprob_options_for_model;
    use crate::LogprobOptions;
    use std::collections::BTreeMap;

    #[test]
    fn tokenizer_bias_applies_only_to_mxr_asks_models() {
        let mut logit_bias = BTreeMap::new();
        logit_bias.insert("1917".into(), 20.0);
        let opts = LogprobOptions {
            top_logprobs: 10,
            logit_bias,
            post_sampling_probs: true,
        };
        let matching = logprob_options_for_model(&opts, "mxr-asks");
        assert!(matching.post_sampling_probs);
        assert_eq!(matching.logit_bias.len(), 1);

        let fallback = logprob_options_for_model(&opts, "openai/gpt-6-luna");
        assert_eq!(fallback.top_logprobs, 10);
        assert!(!fallback.post_sampling_probs);
        assert!(fallback.logit_bias.is_empty());
    }
}
