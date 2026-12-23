use std::time::{Duration, SystemTime};

use yup_oauth2::storage::{TokenInfo, TokenStorage};

use super::{AuthError, GmailAuth, GMAIL_SCOPES, TOKEN_HTTP_TIMEOUT};
use crate::auth_refresh::{read_refreshed_token, refresh_http_error};
use crate::auth_storage::DiskTokenStorage;

pub struct LoopbackRequest<'a> {
    pub redirect_uri: &'a str,
    pub state: &'a str,
    pub code_challenge: &'a str,
    pub login_hint: Option<&'a str>,
}

pub struct LoopbackGrant<'a> {
    pub code: &'a str,
    pub redirect_uri: &'a str,
    pub code_verifier: &'a str,
}

impl GmailAuth {
    pub fn loopback_authorization_url(
        &self,
        request: &LoopbackRequest<'_>,
    ) -> Result<String, AuthError> {
        authorization_url(&self.make_secret(), request)
    }

    pub async fn exchange_loopback_code(
        &mut self,
        grant: &LoopbackGrant<'_>,
    ) -> Result<(), AuthError> {
        let secret = self.make_secret();
        let token_path = self.token_path()?;
        if let Some(parent) = token_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let storage =
            DiskTokenStorage::new_with_service(&self.token_ref, token_path, &self.keychain_service);
        self.exchange_loopback_code_with(secret, storage, grant)
            .await
    }

    async fn exchange_loopback_code_with<S>(
        &mut self,
        secret: yup_oauth2::ApplicationSecret,
        storage: S,
        grant: &LoopbackGrant<'_>,
    ) -> Result<(), AuthError>
    where
        S: TokenStorage + 'static,
    {
        let client = reqwest::Client::builder()
            .timeout(TOKEN_HTTP_TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| AuthError::RefreshUnavailable(error.to_string()))?;
        let response = client
            .post(&secret.token_uri)
            .form(&[
                ("code", grant.code),
                ("client_id", secret.client_id.as_str()),
                ("client_secret", secret.client_secret.as_str()),
                ("redirect_uri", grant.redirect_uri),
                ("grant_type", "authorization_code"),
                ("code_verifier", grant.code_verifier),
            ])
            .send()
            .await
            .map_err(refresh_http_error)?;
        let granted = read_refreshed_token(response).await?;
        let refresh_token = match granted.refresh_token.filter(|token| !token.is_empty()) {
            Some(token) => token,
            None => storage
                .get(GMAIL_SCOPES)
                .await
                .and_then(|existing| existing.refresh_token)
                .filter(|token| !token.is_empty())
                .ok_or_else(|| AuthError::OAuth2("Google did not return a refresh token".into()))?,
        };
        storage
            .set(
                GMAIL_SCOPES,
                TokenInfo {
                    access_token: Some(granted.access_token),
                    refresh_token: Some(refresh_token),
                    expires_at: Some(
                        (SystemTime::now() + Duration::from_secs(u64::from(granted.expires_in)))
                            .into(),
                    ),
                    id_token: granted.id_token,
                },
            )
            .await
            .map_err(|error| AuthError::TokenCacheWrite(error.to_string()))?;
        self.use_cached_auth(Box::new(storage), secret)
    }
}

fn authorization_url(
    secret: &yup_oauth2::ApplicationSecret,
    request: &LoopbackRequest<'_>,
) -> Result<String, AuthError> {
    let mut url = url::Url::parse(&secret.auth_uri)
        .map_err(|error| AuthError::OAuth2(format!("invalid authorization URL: {error}")))?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", &secret.client_id)
            .append_pair("redirect_uri", request.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &GMAIL_SCOPES.join(" "))
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", request.state)
            .append_pair("code_challenge", request.code_challenge)
            .append_pair("code_challenge_method", "S256");
        if let Some(hint) = request.login_hint.filter(|hint| !hint.trim().is_empty()) {
            query.append_pair("login_hint", hint.trim());
        }
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use yup_oauth2::storage::TokenStorageError;

    #[derive(Clone, Default)]
    struct MemoryTokens(Arc<Mutex<Option<TokenInfo>>>);

    #[async_trait::async_trait]
    impl TokenStorage for MemoryTokens {
        async fn set(&self, _scopes: &[&str], token: TokenInfo) -> Result<(), TokenStorageError> {
            *self.0.lock().unwrap() = Some(token);
            Ok(())
        }

        async fn get(&self, _scopes: &[&str]) -> Option<TokenInfo> {
            self.0.lock().unwrap().clone()
        }
    }

    fn auth_against(server: &MockServer) -> (GmailAuth, yup_oauth2::ApplicationSecret) {
        let auth = GmailAuth::new(
            "client-id".into(),
            "client-secret".into(),
            "loopback".into(),
        );
        let mut secret = auth.make_secret();
        secret.token_uri = format!("{}/token", server.uri());
        (auth, secret)
    }

    fn grant() -> LoopbackGrant<'static> {
        LoopbackGrant {
            code: "synthetic-code",
            redirect_uri: "http://127.0.0.1:53111",
            code_verifier: "synthetic-verifier",
        }
    }

    #[test]
    fn authorization_url_carries_the_loopback_redirect_state_and_pkce_challenge() {
        let auth = GmailAuth::new(
            "client-id".into(),
            "client-secret".into(),
            "loopback".into(),
        );
        let url = url::Url::parse(
            &auth
                .loopback_authorization_url(&LoopbackRequest {
                    redirect_uri: "http://127.0.0.1:53111",
                    state: "synthetic-state",
                    code_challenge: "synthetic-challenge",
                    login_hint: Some("person@example.com"),
                })
                .unwrap(),
        )
        .unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(pairs["redirect_uri"], "http://127.0.0.1:53111");
        assert_eq!(pairs["state"], "synthetic-state");
        assert_eq!(pairs["code_challenge"], "synthetic-challenge");
        assert_eq!(pairs["code_challenge_method"], "S256");
        assert_eq!(pairs["client_id"], "client-id");
        assert_eq!(pairs["access_type"], "offline");
        assert_eq!(pairs["prompt"], "consent");
        assert_eq!(pairs["login_hint"], "person@example.com");
        assert_eq!(pairs["scope"], GMAIL_SCOPES.join(" "));
    }

    #[tokio::test]
    async fn exchange_sends_the_verifier_and_redirect_and_stores_the_grant() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code=synthetic-code"))
            .and(body_string_contains("code_verifier=synthetic-verifier"))
            .and(body_string_contains(
                "redirect_uri=http%3A%2F%2F127.0.0.1%3A53111",
            ))
            .and(body_string_contains("client_secret=client-secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "loopback-access",
                "refresh_token": "loopback-refresh",
                "expires_in": 3600,
                "token_type": "Bearer"
            })))
            .expect(1)
            .mount(&server)
            .await;
        let (mut auth, secret) = auth_against(&server);
        let tokens = MemoryTokens::default();

        auth.exchange_loopback_code_with(secret, tokens.clone(), &grant())
            .await
            .unwrap();

        let saved = tokens.get(GMAIL_SCOPES).await.unwrap();
        assert_eq!(saved.refresh_token.as_deref(), Some("loopback-refresh"));
        assert_eq!(auth.access_token().await.unwrap(), "loopback-access");
    }

    #[tokio::test]
    async fn exchange_keeps_the_stored_refresh_token_when_google_omits_one() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "loopback-access",
                "expires_in": 3600,
                "token_type": "Bearer"
            })))
            .mount(&server)
            .await;
        let (mut auth, secret) = auth_against(&server);
        let tokens = MemoryTokens(Arc::new(Mutex::new(Some(TokenInfo {
            access_token: None,
            refresh_token: Some("earlier-refresh".into()),
            expires_at: None,
            id_token: None,
        }))));

        auth.exchange_loopback_code_with(secret, tokens.clone(), &grant())
            .await
            .unwrap();

        assert_eq!(
            tokens
                .get(GMAIL_SCOPES)
                .await
                .unwrap()
                .refresh_token
                .as_deref(),
            Some("earlier-refresh")
        );
    }

    #[tokio::test]
    async fn exchange_without_any_refresh_token_fails_and_stores_nothing() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "loopback-access",
                "expires_in": 3600,
                "token_type": "Bearer"
            })))
            .mount(&server)
            .await;
        let (mut auth, secret) = auth_against(&server);
        let tokens = MemoryTokens::default();

        let error = auth
            .exchange_loopback_code_with(secret, tokens.clone(), &grant())
            .await
            .unwrap_err();

        assert!(matches!(error, AuthError::OAuth2(_)));
        assert!(tokens.get(GMAIL_SCOPES).await.is_none());
    }

    #[tokio::test]
    async fn a_rejected_code_is_an_authorization_error_and_stores_nothing() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"error": "invalid_grant"})),
            )
            .mount(&server)
            .await;
        let (mut auth, secret) = auth_against(&server);
        let tokens = MemoryTokens::default();

        let error = auth
            .exchange_loopback_code_with(secret, tokens.clone(), &grant())
            .await
            .unwrap_err();

        assert!(matches!(error, AuthError::OAuth2(ref code) if code == "invalid_grant"));
        assert!(tokens.get(GMAIL_SCOPES).await.is_none());
    }
}
