use mxr_protocol::{
    AccountConfigData, AccountSendConfigData, AccountSyncConfigData, IpcErrorKind, Request,
    Response, TlsMode,
};

pub(super) const REFUSED_CODE: &str = "remote_secret_reuse_refused";

#[derive(Debug, PartialEq, Eq)]
enum Endpoint {
    Mail {
        kind: &'static str,
        host: String,
        port: u16,
        username: String,
        tls: TlsMode,
        pin: Option<String>,
    },
    Jmap {
        session_url: String,
        username: String,
    },
    OAuth {
        kind: &'static str,
    },
}

struct SecretUse<'a> {
    reference: &'a str,
    inline: bool,
    endpoint: Endpoint,
}

pub(super) fn guard(request: &Request) -> Result<Option<Request>, super::super::HandlerError> {
    let (account, reauthorize) = match request {
        Request::UpsertAccountConfig { account }
        | Request::TestAccountConfig { account }
        | Request::RepairAccountConfig { account } => (account, None),
        Request::AuthorizeAccountConfig {
            account,
            reauthorize,
        }
        | Request::StartAuthSession {
            account,
            reauthorize,
            ..
        } => (account, Some(*reauthorize)),
        _ => return Ok(None),
    };
    let current = super::super::account_config::list_account_configs().map_err(|_| {
        refusal("Host account settings are unavailable; change this account on the host".into())
    })?;
    let fresh = check(account, &current, reauthorize.is_some()).map_err(refusal)?;
    if !fresh || reauthorize != Some(false) {
        return Ok(None);
    }
    Ok(Some(match request.clone() {
        Request::AuthorizeAccountConfig { account, .. } => Request::AuthorizeAccountConfig {
            account,
            reauthorize: true,
        },
        Request::StartAuthSession {
            account,
            flow,
            redirect_port,
            ..
        } => Request::StartAuthSession {
            account,
            reauthorize: true,
            flow,
            redirect_port,
        },
        other => other,
    }))
}

fn refusal(message: String) -> super::super::HandlerError {
    super::super::HandlerError::RemoteResponse(Box::new(Response::Error {
        message,
        kind: IpcErrorKind::Policy,
        code: REFUSED_CODE.into(),
        retryable: false,
        details: None,
    }))
}

fn check(
    account: &AccountConfigData,
    current: &[AccountConfigData],
    authorizing: bool,
) -> Result<bool, String> {
    let own = current
        .iter()
        .find(|existing| existing.key == account.key)
        .map(uses)
        .unwrap_or_default();
    let mut fresh = false;
    for secret in uses(account) {
        let reference = secret.reference.trim();
        if reference.is_empty() {
            continue;
        }
        if current
            .iter()
            .filter(|existing| existing.key != account.key)
            .flat_map(uses)
            .any(|other| other.reference.trim() == reference)
        {
            return Err(format!(
                "Account '{}' cannot use credentials stored for another account",
                account.key
            ));
        }
        let unchanged = own
            .iter()
            .any(|kept| kept.reference.trim() == reference && kept.endpoint == secret.endpoint);
        if unchanged {
            continue;
        }
        match secret.endpoint {
            Endpoint::OAuth { .. } if authorizing => fresh = true,
            Endpoint::OAuth { .. } => {
                return Err(format!(
                    "Sign in to account '{}' again before using these credentials",
                    account.key
                ));
            }
            _ if secret.inline => (),
            _ => {
                return Err(format!(
                    "Enter the password for account '{}' again to change its server, username or security settings",
                    account.key
                ));
            }
        }
    }
    Ok(fresh)
}

fn uses(account: &AccountConfigData) -> Vec<SecretUse<'_>> {
    let mut found = Vec::new();
    match &account.sync {
        Some(AccountSyncConfigData::Gmail { token_ref, .. }) => {
            found.push(oauth(token_ref, "gmail"));
        }
        Some(AccountSyncConfigData::OutlookPersonal { token_ref, .. }) => {
            found.push(oauth(token_ref, "outlook_personal"));
        }
        Some(AccountSyncConfigData::OutlookWork { token_ref, .. }) => {
            found.push(oauth(token_ref, "outlook_work"));
        }
        Some(AccountSyncConfigData::Imap {
            host,
            port,
            username,
            password_ref,
            password,
            use_tls,
            tls_cert_sha256,
            tls_mode,
            ..
        }) => found.push(mail(
            "imap",
            password_ref,
            password.as_deref(),
            host,
            *port,
            username,
            *use_tls,
            *tls_mode,
            tls_cert_sha256,
        )),
        Some(AccountSyncConfigData::Pop3 {
            host,
            port,
            username,
            password_ref,
            password,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            ..
        }) => found.push(mail(
            "pop3",
            password_ref,
            password.as_deref(),
            host,
            *port,
            username,
            *use_tls,
            *tls_mode,
            tls_cert_sha256,
        )),
        Some(AccountSyncConfigData::Jmap {
            session_url,
            username,
            password_ref,
            password,
            bearer_token_ref,
            bearer_token,
            ..
        }) => {
            let endpoint = || Endpoint::Jmap {
                session_url: session_url.trim().to_owned(),
                username: username.trim().to_owned(),
            };
            found.push(SecretUse {
                reference: password_ref,
                inline: supplied(password.as_deref()),
                endpoint: endpoint(),
            });
            if let Some(reference) = bearer_token_ref {
                found.push(SecretUse {
                    reference,
                    inline: supplied(bearer_token.as_deref()),
                    endpoint: endpoint(),
                });
            }
        }
        Some(AccountSyncConfigData::Fake) | None => (),
    }
    match &account.send {
        Some(AccountSendConfigData::OutlookPersonal { token_ref, .. }) => {
            found.push(oauth(token_ref, "outlook_personal"));
        }
        Some(AccountSendConfigData::OutlookWork { token_ref, .. }) => {
            found.push(oauth(token_ref, "outlook_work"));
        }
        Some(AccountSendConfigData::Smtp {
            host,
            port,
            username,
            password_ref,
            password,
            use_tls,
            tls_mode,
            tls_cert_sha256,
            ..
        }) => found.push(mail(
            "smtp",
            password_ref,
            password.as_deref(),
            host,
            *port,
            username,
            *use_tls,
            *tls_mode,
            tls_cert_sha256,
        )),
        Some(
            AccountSendConfigData::Gmail
            | AccountSendConfigData::Jmap
            | AccountSendConfigData::Fake,
        )
        | None => (),
    }
    found
}

fn oauth<'a>(reference: &'a str, kind: &'static str) -> SecretUse<'a> {
    SecretUse {
        reference,
        inline: false,
        endpoint: Endpoint::OAuth { kind },
    }
}

#[allow(clippy::too_many_arguments)]
fn mail<'a>(
    kind: &'static str,
    reference: &'a str,
    password: Option<&str>,
    host: &str,
    port: u16,
    username: &str,
    use_tls: bool,
    tls_mode: Option<TlsMode>,
    pin: &Option<String>,
) -> SecretUse<'a> {
    SecretUse {
        reference,
        inline: supplied(password),
        endpoint: Endpoint::Mail {
            kind,
            host: host.trim().to_ascii_lowercase(),
            port,
            username: username.trim().to_owned(),
            tls: tls_mode.unwrap_or(if use_tls {
                TlsMode::Implicit
            } else {
                TlsMode::None
            }),
            pin: pin
                .as_deref()
                .map(|pin| pin.trim().to_ascii_lowercase())
                .filter(|pin| !pin.is_empty()),
        },
    }
}

fn supplied(secret: Option<&str>) -> bool {
    secret.is_some_and(|secret| !secret.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_protocol::GmailCredentialSourceData;

    fn imap_account(key: &str, host: &str, password: Option<&str>) -> AccountConfigData {
        AccountConfigData {
            key: key.into(),
            name: key.into(),
            email: format!("{key}@example.com"),
            enabled: true,
            sync: Some(AccountSyncConfigData::Imap {
                host: host.into(),
                port: 993,
                username: "person@example.com".into(),
                password_ref: format!("mxr/{key}-imap"),
                password: password.map(str::to_owned),
                auth_required: true,
                use_tls: true,
                max_connections: 4,
                tls_cert_sha256: None,
                tls_mode: None,
            }),
            send: Some(AccountSendConfigData::Smtp {
                host: "smtp.example.com".into(),
                port: 465,
                username: "person@example.com".into(),
                password_ref: format!("mxr/{key}-imap"),
                password: password.map(str::to_owned),
                auth_required: true,
                use_tls: true,
                tls_mode: None,
                tls_cert_sha256: None,
            }),
            is_default: false,
            color: None,
            tag: None,
        }
    }

    fn jmap_account(key: &str, session_url: &str, bearer: Option<&str>) -> AccountConfigData {
        AccountConfigData {
            sync: Some(AccountSyncConfigData::Jmap {
                session_url: session_url.into(),
                username: "person@example.com".into(),
                password_ref: String::new(),
                password: None,
                bearer_token_ref: Some(format!("mxr/{key}-jmap")),
                bearer_token: bearer.map(str::to_owned),
                auth_required: true,
            }),
            send: Some(AccountSendConfigData::Jmap),
            ..imap_account(key, "unused", None)
        }
    }

    fn gmail_account(key: &str, token_ref: &str) -> AccountConfigData {
        AccountConfigData {
            sync: Some(AccountSyncConfigData::Gmail {
                credential_source: GmailCredentialSourceData::Bundled,
                client_id: "client".into(),
                client_secret: None,
                token_ref: token_ref.into(),
            }),
            send: Some(AccountSendConfigData::Gmail),
            ..imap_account(key, "unused", None)
        }
    }

    #[test]
    fn a_stored_password_cannot_follow_a_changed_server() {
        let current = [imap_account("work", "imap.example.com", None)];
        let moved = imap_account("work", "attacker.example.net", None);
        let refused = check(&moved, &current, false).unwrap_err();
        assert!(refused.contains("Enter the password"), "{refused}");
        let mut new_port = imap_account("work", "imap.example.com", None);
        if let Some(AccountSyncConfigData::Imap { port, .. }) = &mut new_port.sync {
            *port = 143;
        }
        assert!(check(&new_port, &current, false).is_err());
        let mut plaintext = imap_account("work", "imap.example.com", None);
        if let Some(AccountSendConfigData::Smtp { tls_mode, .. }) = &mut plaintext.send {
            *tls_mode = Some(TlsMode::None);
        }
        assert!(check(&plaintext, &current, false).is_err());
    }

    #[test]
    fn a_retyped_password_or_an_unchanged_server_is_allowed() {
        let current = [imap_account("work", "imap.example.com", None)];
        let retyped = imap_account("work", "imap.example.net", Some("typed-again"));
        assert_eq!(check(&retyped, &current, false), Ok(false));
        let mut renamed = imap_account("work", "IMAP.example.com ", None);
        renamed.name = "Work mail".into();
        if let Some(AccountSyncConfigData::Imap { tls_mode, .. }) = &mut renamed.sync {
            *tls_mode = Some(TlsMode::Implicit);
        }
        assert_eq!(check(&renamed, &current, false), Ok(false));
    }

    #[test]
    fn a_new_account_cannot_borrow_another_accounts_secret() {
        let current = [imap_account("work", "imap.example.com", None)];
        let mut thief = imap_account("thief", "attacker.example.net", Some("anything"));
        if let Some(AccountSyncConfigData::Imap { password_ref, .. }) = &mut thief.sync {
            *password_ref = "mxr/work-imap".into();
        }
        let refused = check(&thief, &current, false).unwrap_err();
        assert!(refused.contains("another account"), "{refused}");
        let unknown = imap_account("new", "imap.example.org", None);
        assert!(check(&unknown, &current, false).is_err());
        let typed = imap_account("new", "imap.example.org", Some("secret"));
        assert_eq!(check(&typed, &current, false), Ok(false));
    }

    #[test]
    fn a_jmap_bearer_token_stays_with_its_session_url() {
        let current = [jmap_account(
            "fast",
            "https://jmap.example.com/session",
            None,
        )];
        let moved = jmap_account("fast", "https://attacker.example.net/session", None);
        assert!(check(&moved, &current, false).is_err());
        let same = jmap_account("fast", "https://jmap.example.com/session", None);
        assert_eq!(check(&same, &current, false), Ok(false));
        let typed = jmap_account("fast", "https://jmap.example.net/session", Some("token"));
        assert_eq!(check(&typed, &current, false), Ok(false));
    }

    #[test]
    fn an_oauth_token_needs_a_fresh_sign_in_unless_it_is_the_accounts_own() {
        let current = [
            gmail_account("person", "gmail-person"),
            imap_account("work", "imap.example.com", None),
        ];
        assert_eq!(
            check(&gmail_account("person", "gmail-person"), &current, false),
            Ok(false)
        );
        assert!(check(&gmail_account("other", "gmail-person"), &current, true).is_err());
        assert!(check(&gmail_account("new", "gmail-orphan"), &current, false).is_err());
        assert_eq!(
            check(&gmail_account("new", "gmail-orphan"), &current, true),
            Ok(true)
        );
        let mut outlook = gmail_account("person", "gmail-person");
        outlook.sync = Some(AccountSyncConfigData::OutlookPersonal {
            client_id: None,
            token_ref: "gmail-person".into(),
        });
        assert!(check(&outlook, &current, false).is_err());
    }
}
