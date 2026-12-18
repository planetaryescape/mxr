pub(super) fn project(
    snapshot: &mut mxr_protocol::LlmStatusSnapshot,
    allow_ai: bool,
    policy_key: String,
) {
    snapshot.policy_key = Some(policy_key);
    snapshot.base_url = None;
    snapshot.api_key_env = None;
    snapshot.keys.clear();
    if !allow_ai {
        snapshot.enabled = false;
        snapshot.provider = "disabled".into();
        snapshot.model.clear();
        snapshot.configured_model.clear();
        snapshot.api_key_present = false;
        snapshot.supports_streaming = false;
        snapshot.observations.clear();
        snapshot.features.clear();
        snapshot.fallback_model = None;
        snapshot.policy_key = None;
        snapshot.fallback_error = None;
        snapshot.background_paused_until = None;
        snapshot.backfill_held.clear();
        return;
    }
    if snapshot.fallback_error.is_some() {
        snapshot.fallback_error = Some("Fallback is unavailable; inspect it on the host".into());
    }
    for feature in &mut snapshot.features {
        feature.base_url = None;
        if let Some(endpoint) = &mut feature.endpoint {
            endpoint.base_url.clear();
        }
        for endpoint in &mut feature.fallback_endpoints {
            endpoint.base_url.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn configured() -> mxr_protocol::LlmStatusSnapshot {
        serde_json::from_value(serde_json::json!({
            "enabled": true, "provider": "openai_compatible", "model": "visible-model",
            "configured_model": "visible-model", "base_url": "https://PRIVATE_ENDPOINT_SENTINEL.invalid/key",
            "api_key_env": "PRIVATE_ENV_SENTINEL", "api_key_present": true,
            "context_window": 8192, "supports_streaming": true, "request_timeout_secs": 30,
            "keys": [{"provider":"openrouter", "present":true, "source":"stored",
                "location":"/private/PRIVATE_FILE_SENTINEL", "env_var":"PRIVATE_ENV_SENTINEL"}],
            "fallback_error": "PRIVATE_ERROR_SENTINEL",
            "features": [{"feature":"summarize", "enabled":true, "model":"visible-model",
                "routed":false, "cloud":false, "base_url":"https://PRIVATE_ENDPOINT_SENTINEL.invalid/key",
                "endpoint":{"base_url":"https://PRIVATE_ENDPOINT_SENTINEL.invalid/key", "model":"visible-model",
                    "state":"cooling", "reason":"unreachable", "next":false},
                "fallback_endpoints":[{"base_url":"https://PRIVATE_FALLBACK_SENTINEL.invalid/v1", "model":"gemma4:latest",
                    "state":"ok", "next":true}]}],
        })).unwrap()
    }
    #[test]
    fn remote_health_preserves_models_and_outcomes_without_host_credential_locations() {
        let mut status = configured();
        project(&mut status, true, "boot:1".into());
        assert!(status.enabled);
        assert_eq!(status.model, "visible-model");
        assert_eq!(
            status.features[0].endpoint.as_ref().unwrap().state,
            mxr_protocol::LlmRouteStateData::Cooling
        );
        assert_eq!(
            status.features[0].fallback_endpoints[0].model,
            "gemma4:latest"
        );
        assert!(status.features[0].fallback_endpoints[0].base_url.is_empty());
        assert!(!serde_json::to_string(&status).unwrap().contains("SENTINEL"));
        assert!(status.keys.is_empty());
    }
}
