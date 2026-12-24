use super::admin::{key, refusal};
use super::*;
use mxr_protocol::{
    AccountConfigData, AccountSyncConfigData, AuthCodeData, AuthFlowData, AuthSessionData,
    AuthSessionId, AuthSessionStateData, GmailCredentialSourceData, Response,
};

const MAIL: [RemoteCapability; 4] = [
    RemoteCapability::MailRead,
    RemoteCapability::MailSend,
    RemoteCapability::MailTriage,
    RemoteCapability::MailAi,
];

fn gmail_account() -> AccountConfigData {
    AccountConfigData {
        key: "gmail-person@example.com".into(),
        name: "person@example.com".into(),
        email: "person@example.com".into(),
        enabled: true,
        sync: Some(AccountSyncConfigData::Gmail {
            credential_source: GmailCredentialSourceData::Custom,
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

fn host_configuration(account_id: mxr_core::AccountId) -> Vec<Request> {
    let session_id = AuthSessionId("missing".into());
    vec![
        Request::StartAuthSession {
            account: gmail_account(),
            reauthorize: true,
            flow: AuthFlowData::Auto,
            redirect_port: Some(53111),
        },
        Request::GetAuthSession {
            session_id: session_id.clone(),
        },
        Request::CancelAuthSession {
            session_id: session_id.clone(),
        },
        Request::CompleteAuthSession {
            session_id,
            save_account: true,
            authorization: None,
        },
        Request::AuthorizeAccountConfig {
            account: gmail_account(),
            reauthorize: false,
        },
        Request::UpsertAccountConfig {
            account: gmail_account(),
        },
        Request::TestAccountConfig {
            account: gmail_account(),
        },
        Request::DiscoverAccountSettings {
            email: "person@gmail.com".into(),
        },
        Request::RepairAccountConfig {
            account: gmail_account(),
        },
        Request::DisableAccountConfig {
            key: "gmail-person@example.com".into(),
        },
        Request::RemoveAccountConfig {
            key: "gmail-person@example.com".into(),
            purge_local_data: false,
            dry_run: true,
        },
        Request::SetDefaultAccount {
            key: "gmail-person@example.com".into(),
        },
        Request::SetAccountIdentity {
            key: "gmail-person@example.com".into(),
            color: None,
            tag: Some("ME".into()),
            dry_run: true,
        },
        Request::AddAccountAddress {
            account_id: account_id.clone(),
            email: "alias@example.com".into(),
            primary: false,
            dry_run: true,
        },
        Request::RemoveAccountAddress {
            account_id: account_id.clone(),
            email: "alias@example.com".into(),
            dry_run: true,
        },
        Request::SetPrimaryAccountAddress {
            account_id,
            email: "alias@example.com".into(),
        },
        Request::SetAssistantModel {
            model: "missing".into(),
            dry_run: true,
        },
        Request::EnableSemantic { enabled: false },
        Request::BackfillSemantic,
        Request::ReindexSemantic { force: false },
        Request::InstallSemanticProfile {
            profile: mxr_core::SemanticProfile::BgeSmallEnV15,
        },
        Request::UseSemanticProfile {
            profile: mxr_core::SemanticProfile::BgeSmallEnV15,
        },
    ]
}

#[tokio::test]
async fn host_configuration_needs_remote_admin_even_with_every_mail_grant() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (mail, mail_secret) = key(&state, "mail phone", &MAIL).await;
    let (admin, _) = key(
        &state,
        "admin phone",
        &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
    )
    .await;
    for request in host_configuration(state.default_account_id()) {
        assert!(
            remote::grant_denial(&admin, &request).is_none(),
            "{request:?} must pass the grant check with remote_admin"
        );
        let (code, message, details) =
            refusal(remote::read(&state, &mail.client_id, &mail_secret, &request).await);
        assert_eq!(code, "remote_grant_required", "{request:?}");
        assert!(message.contains("only the host can grant it"), "{message}");
        let details = details.unwrap();
        assert_eq!(
            details["missing_capabilities"],
            serde_json::json!(["remote_admin"])
        );
        assert_eq!(
            details["grant_command"],
            format!(
                "mxr serve clients grant {} --allow-admin --confirm",
                mail.client_id
            )
        );
    }
    assert!(state.auth_sessions.lock().is_empty());
}

#[tokio::test]
async fn an_admin_phone_runs_host_configuration_past_the_grant_check() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (admin, admin_secret) = key(
        &state,
        "admin phone",
        &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
    )
    .await;
    for request in [
        Request::RemoveAccountConfig {
            key: "missing".into(),
            purge_local_data: false,
            dry_run: true,
        },
        Request::SetAccountIdentity {
            key: "missing".into(),
            color: None,
            tag: Some("ME".into()),
            dry_run: true,
        },
        Request::SetAssistantModel {
            model: "missing".into(),
            dry_run: true,
        },
    ] {
        if let Err(error) = remote::read(&state, &admin.client_id, &admin_secret, &request).await {
            if let Response::Error { code, message, .. } = error.into_response() {
                assert_ne!(code, "remote_grant_required", "{request:?}: {message}");
                assert_ne!(code, "remote_authority_denied", "{request:?}: {message}");
            }
        }
    }
    assert!(matches!(
        remote::read(
            &state,
            &admin.client_id,
            &admin_secret,
            &Request::GetSemanticStatus
        )
        .await,
        Ok(ResponseData::SemanticStatus { .. })
    ));
}

async fn session(
    state: &Arc<AppState>,
    client_id: &str,
    secret: &RemoteSecret,
    request: Request,
) -> Result<AuthSessionData, (String, String)> {
    match remote::read(state, client_id, secret, &request).await {
        Ok(ResponseData::AuthSession { session }) => Ok(session),
        Ok(other) => panic!("expected an auth session, got {other:?}"),
        Err(error) => match error.into_response() {
            Response::Error { code, message, .. } => Err((code, message)),
            other => panic!("expected an error, got {other:?}"),
        },
    }
}

#[tokio::test]
async fn a_sign_in_belongs_to_the_admin_phone_that_started_it() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let grants = [RemoteCapability::MailRead, RemoteCapability::RemoteAdmin];
    let (owner, owner_secret) = key(&state, "owner phone", &grants).await;
    let (other, other_secret) = key(&state, "other phone", &grants).await;
    let started = session(
        &state,
        &owner.client_id,
        &owner_secret,
        Request::StartAuthSession {
            account: gmail_account(),
            reauthorize: true,
            flow: AuthFlowData::Auto,
            redirect_port: Some(53111),
        },
    )
    .await
    .unwrap();
    assert_eq!(started.state, AuthSessionStateData::WaitingForUser);
    let id = started.session_id.clone();

    for request in [
        Request::GetAuthSession {
            session_id: id.clone(),
        },
        Request::CompleteAuthSession {
            session_id: id.clone(),
            save_account: true,
            authorization: Some(AuthCodeData {
                code: "synthetic-code".into(),
                state: "forged".into(),
            }),
        },
        Request::CancelAuthSession {
            session_id: id.clone(),
        },
    ] {
        let (_, message) = session(&state, &other.client_id, &other_secret, request.clone())
            .await
            .expect_err("another phone must not reach this sign-in");
        assert!(message.contains("another device"), "{request:?}: {message}");
    }

    let polled = session(
        &state,
        &owner.client_id,
        &owner_secret,
        Request::GetAuthSession {
            session_id: id.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(polled.state, AuthSessionStateData::WaitingForUser);
    let cancelled = session(
        &state,
        &owner.client_id,
        &owner_secret,
        Request::CancelAuthSession { session_id: id },
    )
    .await
    .unwrap();
    assert_eq!(cancelled.state, AuthSessionStateData::Cancelled);
    assert!(state.auth_sessions.lock().is_empty());
}

fn stored_imap_account(host: &str, password: Option<&str>) -> AccountConfigData {
    AccountConfigData {
        key: "work".into(),
        name: "Work".into(),
        email: "person@example.test".into(),
        enabled: true,
        sync: Some(AccountSyncConfigData::Imap {
            host: host.into(),
            port: 1,
            username: "person@example.test".into(),
            password_ref: "mxr/work-imap".into(),
            password: password.map(str::to_owned),
            auth_required: true,
            use_tls: false,
            max_connections: 1,
            tls_cert_sha256: None,
            tls_mode: None,
        }),
        send: None,
        is_default: false,
        color: None,
        tag: None,
    }
}

#[test]
fn a_remote_admin_cannot_send_a_stored_password_to_another_server() {
    let temp = tempfile::tempdir().unwrap();
    let config_dir = temp.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("config.toml"),
        r#"
[accounts.work]
name = "Work"
email = "person@example.test"

[accounts.work.sync]
type = "imap"
host = "127.0.0.1"
port = 1
username = "person@example.test"
password_ref = "mxr/work-imap"
use_tls = false
"#,
    )
    .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    temp_env::with_vars(
        [
            ("MXR_CONFIG_DIR", Some(config_dir.clone().into_os_string())),
            (
                "MXR_DATA_DIR",
                Some(temp.path().join("data").into_os_string()),
            ),
            ("MXR_KEYCHAIN", Some("off".into())),
        ],
        || {
            runtime.block_on(async {
                let state = Arc::new(AppState::in_memory().await.unwrap());
                let (admin, secret) = key(
                    &state,
                    "admin phone",
                    &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
                )
                .await;
                for request in [
                    Request::TestAccountConfig {
                        account: stored_imap_account("attacker.example.net", None),
                    },
                    Request::RepairAccountConfig {
                        account: stored_imap_account("attacker.example.net", None),
                    },
                    Request::UpsertAccountConfig {
                        account: stored_imap_account("attacker.example.net", None),
                    },
                ] {
                    let (code, message, _) =
                        refusal(remote::read(&state, &admin.client_id, &secret, &request).await);
                    assert_eq!(code, "remote_secret_reuse_refused", "{request:?}");
                    assert!(message.contains("Enter the password"), "{message}");
                }
                assert!(
                    std::fs::read_to_string(config_dir.join("config.toml"))
                        .unwrap()
                        .contains("host = \"127.0.0.1\""),
                    "a refused upsert must not change the host config"
                );
                for account in [
                    stored_imap_account("127.0.0.1", None),
                    stored_imap_account("localhost", Some("typed-again")),
                ] {
                    let request = Request::TestAccountConfig { account };
                    let reply = remote::read(&state, &admin.client_id, &secret, &request).await;
                    let text = match reply {
                        Ok(data) => serde_json::to_string(&data).unwrap(),
                        Err(error) => match error.into_response() {
                            Response::Error { code, message, .. } => {
                                assert_ne!(code, "remote_secret_reuse_refused", "{message}");
                                message
                            }
                            other => panic!("expected an error, got {other:?}"),
                        },
                    };
                    assert!(!text.contains("mxr/work-imap"), "{text}");
                    assert!(!text.contains(&*temp.path().to_string_lossy()), "{text}");
                }
            });
        },
    );
}
