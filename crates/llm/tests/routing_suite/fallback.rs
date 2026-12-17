#![expect(
    clippy::unwrap_used,
    reason = "test fixtures unwrap mock servers and fail loudly"
)]

//! A model on the user's own endpoint with a hosted fallback behind it
//! (`[llm.fallback]`), against mock servers standing in for the endpoint,
//! OpenAI and OpenRouter. Real time, short waits: an endpoint that answers
//! 503 with `retry-after: 1` cools for one second instead of a minute.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mxr_llm::{
    routes_for_model, ApiKey, ApiKeySource, ChatMessage, CompletionRequest, Endpoint,
    EndpointRoute, LlmError, LlmFeature, LlmRuntime, OpenAiCompatibleConfig, RouteHealth,
    RouteProvider, RouteState, RoutedProvider, RoutedProviderConfig,
};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LOCAL_MODEL: &str = "gemma4:latest";
const FALLBACK_MODEL: &str = "gpt-6-luna";
const OPENROUTER_KEY: &str = "sk-or-test-openrouter-key";

#[derive(Default)]
struct Keys(Mutex<HashMap<RouteProvider, String>>);

impl ApiKeySource for Keys {
    fn api_key(&self, provider: RouteProvider) -> Option<ApiKey> {
        self.0.lock().unwrap().get(&provider).map(ApiKey::new)
    }
}

/// BK's setup: only an OpenRouter key, so the chain is the endpoint, then
/// OpenRouter (OpenAI is skipped for want of a key).
fn openrouter_only() -> Arc<Keys> {
    let keys = Keys::default();
    keys.0
        .lock()
        .unwrap()
        .insert(RouteProvider::OpenRouter, OPENROUTER_KEY.to_string());
    Arc::new(keys)
}

struct Rig {
    local: MockServer,
    openai: MockServer,
    openrouter: MockServer,
    health: RouteHealth,
    runtime: Arc<LlmRuntime>,
    endpoint: EndpointRoute,
}

impl Rig {
    /// The endpoint with the fallback behind it.
    async fn new() -> Self {
        Self::build(true, None).await
    }

    /// The endpoint alone, as a feature withheld from the fallback gets it.
    async fn withheld() -> Self {
        Self::build(false, None).await
    }

    async fn build(with_fallback: bool, local_url: Option<String>) -> Self {
        let local = MockServer::start().await;
        let openai = MockServer::start().await;
        let openrouter = MockServer::start().await;
        let keys = openrouter_only();
        let health = RouteHealth::default();
        let base_url = local_url.unwrap_or_else(|| format!("{}/v1", local.uri()));
        let routes = if with_fallback {
            routes_for_model(FALLBACK_MODEL, Endpoint::Default).unwrap()
        } else {
            Vec::new()
        };
        let mut config = RoutedProviderConfig::new(
            FALLBACK_MODEL.to_string(),
            routes,
            128_000,
            Duration::from_secs(10),
            keys.clone(),
            health.clone(),
        );
        config.openai_base_url = openai.uri();
        config.openrouter_base_url = openrouter.uri();
        config.endpoint = Some(OpenAiCompatibleConfig {
            base_url: base_url.clone(),
            api_key: None,
            model: LOCAL_MODEL.to_string(),
            context_window: 32_768,
            request_timeout: Duration::from_secs(10),
        });
        let runtime = Arc::new(LlmRuntime::with_route_health(
            Arc::new(RoutedProvider::new(config)),
            health.clone(),
        ));
        Self {
            local,
            openai,
            openrouter,
            health,
            runtime,
            endpoint: EndpointRoute::new(&base_url, LOCAL_MODEL, ""),
        }
    }

    async fn background(
        &self,
        feature: LlmFeature,
    ) -> Result<mxr_llm::CompletionResponse, LlmError> {
        self.runtime
            .for_feature(feature)
            .complete_background(request())
            .await
    }

    async fn foreground(&self) -> Result<mxr_llm::CompletionResponse, LlmError> {
        self.runtime
            .for_feature(LlmFeature::Summarize)
            .complete(request())
            .await
    }

    fn endpoint_state(&self) -> RouteState {
        self.health.view(&self.endpoint).state
    }

    /// The local server's traffic as `METHOD /path`, in order.
    async fn local_calls(&self) -> Vec<String> {
        calls(&self.local).await
    }
}

async fn calls(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| format!("{} {}", request.method, request.url.path()))
        .collect()
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

fn request() -> CompletionRequest {
    CompletionRequest {
        messages: vec![
            ChatMessage::system("Write a gist."),
            ChatMessage::user("A thread."),
        ],
        max_tokens: Some(400),
        temperature: Some(0.1),
    }
}

fn completion(model: &str, content: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "model": model,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": content},
            "finish_reason": "stop"
        }]
    }))
}

/// Out for a second: what a sleeping machine behind a tunnel answers, with
/// a short `retry-after` so the test needn't wait a minute.
fn out_for_a_second() -> ResponseTemplate {
    ResponseTemplate::new(503).insert_header("retry-after", "1")
}

async fn local_answers(rig: &Rig) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(LOCAL_MODEL, "from local"))
        .mount(&rig.local)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
        .mount(&rig.local)
        .await;
}

async fn local_is_out(rig: &Rig, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(reply.clone())
        .mount(&rig.local)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(reply)
        .mount(&rig.local)
        .await;
}

async fn openrouter_answers(rig: &Rig) {
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(completion("openai/gpt-6-luna", "from openrouter"))
        .mount(&rig.openrouter)
        .await;
}

fn wait_past_the_retry_after() -> tokio::time::Sleep {
    tokio::time::sleep(Duration::from_millis(1_100))
}

#[tokio::test]
async fn a_local_outage_costs_one_attempt_for_a_batch_then_the_fallback_answers() {
    let rig = Rig::new().await;
    local_is_out(&rig, ResponseTemplate::new(503)).await;
    openrouter_answers(&rig).await;

    for _ in 0..10 {
        let response = rig.background(LlmFeature::Summarize).await.unwrap();
        assert_eq!(response.content, "from openrouter");
        assert_eq!(response.model, "openai/gpt-6-luna via OpenRouter");
    }

    assert_eq!(
        rig.local_calls().await,
        ["POST /v1/chat/completions"],
        "one failed local attempt, not ten"
    );
    assert_eq!(bodies(&rig.openrouter).await.len(), 10);
    assert!(
        calls(&rig.openai).await.is_empty(),
        "no OpenAI key, no call"
    );
    assert_eq!(rig.endpoint_state(), RouteState::Cooling);

    let local = bodies(&rig.local).await;
    assert_eq!(local[0]["model"], LOCAL_MODEL);
    assert!(local[0]["temperature"].is_number());
    let cloud = bodies(&rig.openrouter).await;
    assert_eq!(cloud[0]["model"], "openai/gpt-6-luna");
    assert!(cloud[0].get("temperature").is_none(), "{}", cloud[0]);
}

/// Which side answered decides the label a client shows: the endpoint on
/// this machine is local even though a hosted fallback stands behind it.
#[tokio::test]
async fn an_answer_says_whether_it_came_from_this_machine() {
    let rig = Rig::new().await;
    local_answers(&rig).await;
    openrouter_answers(&rig).await;
    let pinned = rig.runtime.for_feature(LlmFeature::Summarize).pin();
    assert!(pinned.leaves_machine(), "the fallback may take a request");
    assert_eq!(pinned.answer_tokens(400), 400 + 2048);
    let withheld = Rig::withheld().await;
    assert_eq!(
        withheld
            .runtime
            .for_feature(LlmFeature::Summarize)
            .pin()
            .answer_tokens(400),
        400
    );

    let local = rig.foreground().await.unwrap();
    assert!(
        pinned.answered_on_this_machine(&local.model),
        "{}",
        local.model
    );

    rig.local.reset().await;
    local_is_out(&rig, out_for_a_second()).await;
    let hosted = rig.foreground().await.unwrap();
    assert_eq!(hosted.content, "from openrouter");
    assert!(
        !pinned.answered_on_this_machine(&hosted.model),
        "{}",
        hosted.model
    );
}

#[tokio::test]
async fn a_withheld_feature_waits_for_its_endpoint_and_resumes_there() {
    let rig = Rig::withheld().await;
    openrouter_answers(&rig).await;
    local_is_out(&rig, out_for_a_second()).await;
    const FEATURE: LlmFeature = LlmFeature::RelationshipSummary;
    let feature = rig.runtime.for_feature(FEATURE);

    let error = rig.background(FEATURE).await.unwrap_err();
    assert!(error.is_endpoint_failure(), "{error:?}");
    feature.record_background_failure("contact", "fp", &error);
    let error = rig.background(FEATURE).await.unwrap_err();
    assert!(matches!(error, LlmError::CircuitOpen { .. }), "{error:?}");
    assert!(rig
        .runtime
        .background_recovery_due(&[FEATURE])
        .await
        .is_empty());

    rig.local.reset().await;
    local_answers(&rig).await;
    wait_past_the_retry_after().await;
    assert_eq!(
        rig.runtime.background_recovery_due(&[FEATURE]).await,
        [FEATURE]
    );
    assert_eq!(rig.runtime.take_deferred_background(FEATURE), ["contact"]);
    let response = rig.background(FEATURE).await.unwrap();
    assert_eq!(response.content, "from local");

    assert!(
        calls(&rig.openrouter).await.is_empty(),
        "nothing reached the cloud"
    );
    assert!(
        calls(&rig.openai).await.is_empty(),
        "nothing reached the cloud"
    );
    let pinned = feature.pin();
    assert!(
        !pinned.leaves_machine(),
        "a loopback endpoint alone stays local"
    );
    assert_eq!(pinned.base_url(), Some(rig.endpoint.base_url.as_str()));
}

#[tokio::test]
async fn three_tier_chain_falls_back_from_primary_through_cloud_to_trailing_endpoint_and_recovers()
{
    let gateway = MockServer::start().await;
    let openai = MockServer::start().await;
    let openrouter = MockServer::start().await;
    let hume = MockServer::start().await;
    let keys = openrouter_only();
    let health = RouteHealth::default();

    let gateway_url = format!("{}/v1", gateway.uri());
    let hume_url = format!("{}/v1", hume.uri());
    let routes = routes_for_model(FALLBACK_MODEL, Endpoint::Default).unwrap();
    let mut config = RoutedProviderConfig::new(
        FALLBACK_MODEL.to_string(),
        routes.clone(),
        128_000,
        Duration::from_secs(10),
        keys.clone(),
        health.clone(),
    );
    config.openai_base_url = openai.uri();
    config.openrouter_base_url = openrouter.uri();
    config.endpoint = Some(OpenAiCompatibleConfig {
        base_url: gateway_url.clone(),
        api_key: None,
        model: FALLBACK_MODEL.to_string(),
        context_window: 64_000,
        request_timeout: Duration::from_secs(10),
    });
    config
        .fallback_endpoints
        .push(mxr_llm::EndpointTargetConfig {
            config: OpenAiCompatibleConfig {
                base_url: hume_url.clone(),
                api_key: None,
                model: LOCAL_MODEL.to_string(),
                context_window: 32_768,
                request_timeout: Duration::from_secs(10),
            },
            api_key_env: String::new(),
        });
    let provider = Arc::new(RoutedProvider::new(config));
    let runtime = Arc::new(LlmRuntime::with_route_health(provider, health.clone()));

    let pinned = runtime.for_feature(LlmFeature::Summarize).pin();
    assert_eq!(runtime.capabilities().context_window, 32_768);
    assert!(pinned.leaves_machine());

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(out_for_a_second())
        .mount(&gateway)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(out_for_a_second())
        .mount(&gateway)
        .await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&openrouter)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(LOCAL_MODEL, "from hume"))
        .mount(&hume)
        .await;

    let response = runtime
        .for_feature(LlmFeature::Summarize)
        .complete_background(request())
        .await
        .unwrap();
    assert_eq!(response.content, "from hume");
    assert_eq!(response.model, LOCAL_MODEL);

    let hume_bodies = bodies(&hume).await;
    assert_eq!(hume_bodies.len(), 1);
    assert_eq!(hume_bodies[0]["model"], LOCAL_MODEL);
    assert!(hume_bodies[0]["temperature"].is_number());

    let primary_route = EndpointRoute::new(&gateway_url, FALLBACK_MODEL, "");
    let hume_route = EndpointRoute::new(&hume_url, LOCAL_MODEL, "");
    let (primary_status, hosted_statuses, trailing_statuses) =
        mxr_llm::chain_statuses_with_endpoints(
            &primary_route,
            &routes,
            &[hume_route],
            keys.as_ref(),
            &health,
        );
    assert_eq!(primary_status.view.state, RouteState::Cooling);
    assert!(!primary_status.next);
    assert!(hosted_statuses.iter().all(|route| !route.next));
    assert_eq!(trailing_statuses.len(), 1);
    assert_eq!(trailing_statuses[0].view.state, RouteState::Ok);
    assert!(trailing_statuses[0].next);

    let second = runtime
        .for_feature(LlmFeature::Summarize)
        .complete_background(request())
        .await
        .unwrap();
    assert_eq!(second.content, "from hume");
    assert_eq!(calls(&gateway).await.len(), 1);
    assert_eq!(calls(&openrouter).await.len(), 1);
    assert_eq!(calls(&hume).await.len(), 2);

    gateway.reset().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(FALLBACK_MODEL, "from gateway"))
        .mount(&gateway)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
        .mount(&gateway)
        .await;
    wait_past_the_retry_after().await;

    let recovered = runtime
        .for_feature(LlmFeature::Summarize)
        .complete_background(request())
        .await
        .unwrap();
    assert_eq!(recovered.content, "from gateway");
}
