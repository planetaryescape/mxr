use super::super::ResponseData;
use mxr_protocol::Response;
use std::sync::LazyLock;

const SECRET_KEYS: [&str; 3] = ["password", "bearer_token", "client_secret"];
const SECRET_PLACEHOLDER: &str = "<secret ref>";
const PATH_PLACEHOLDER: &str = "<host path>";
const MIN_SECRET_LEN: usize = 3;

static HOST_PATH: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(^|[\s'"(=\[<,])(?:~?/[^\s'"`)\]>,;]+|[A-Za-z]:\\[^\s'"`)\]>,;]*)"#)
        .expect("host path pattern")
});

pub(super) struct AdminRedaction {
    secrets: Vec<String>,
}

impl AdminRedaction {
    pub(super) fn for_request(request: &mxr_protocol::Request) -> Self {
        let mut found = Vec::new();
        if let Ok(value) = serde_json::to_value(request) {
            collect_secrets(&value, &mut found);
        }
        if let Ok(accounts) = super::super::account_config::list_account_configs() {
            if let Ok(value) = serde_json::to_value(accounts) {
                collect_secrets(&value, &mut found);
            }
        }
        Self::new(found)
    }

    fn new(found: Vec<String>) -> Self {
        let mut secrets: Vec<String> = found
            .into_iter()
            .flat_map(|secret| {
                let scoped = mxr_config::scoped_credential_service(&secret);
                [secret, scoped]
            })
            .chain([mxr_config::gmail_oauth_keychain_service()])
            .map(|secret| secret.trim().to_owned())
            .filter(|secret| secret.len() >= MIN_SECRET_LEN)
            .collect();
        secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        secrets.dedup();
        Self { secrets }
    }

    pub(super) fn text(&self, text: &str) -> String {
        let mut redacted = text.to_owned();
        for secret in &self.secrets {
            redacted = redacted.replace(secret.as_str(), SECRET_PLACEHOLDER);
        }
        HOST_PATH
            .replace_all(&redacted, format!("${{1}}{PATH_PLACEHOLDER}"))
            .into_owned()
    }

    fn json(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) => *text = self.text(text),
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| self.json(item)),
            serde_json::Value::Object(fields) => {
                fields.values_mut().for_each(|field| self.json(field));
            }
            _ => (),
        }
    }

    pub(super) fn error(&self, mut response: Response) -> Response {
        if let Response::Error {
            message, details, ..
        } = &mut response
        {
            *message = self.text(message);
            if let Some(details) = details {
                self.json(details);
            }
        }
        response
    }

    pub(super) fn data(&self, data: &mut ResponseData) {
        match data {
            ResponseData::AccountOperation { result } => {
                result.summary = self.text(&result.summary);
                for step in [
                    &mut result.save,
                    &mut result.auth,
                    &mut result.sync,
                    &mut result.send,
                ]
                .into_iter()
                .flatten()
                {
                    step.detail = self.text(&step.detail);
                }
            }
            ResponseData::AuthSession { session } => {
                for text in [&mut session.message, &mut session.error]
                    .into_iter()
                    .flatten()
                {
                    *text = self.text(text);
                }
            }
            _ => (),
        }
    }
}

fn collect_secrets(value: &serde_json::Value, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Array(items) => {
            items.iter().for_each(|item| collect_secrets(item, found));
        }
        serde_json::Value::Object(fields) => {
            for (key, field) in fields {
                match field {
                    serde_json::Value::String(secret)
                        if key.ends_with("_ref") || SECRET_KEYS.contains(&key.as_str()) =>
                    {
                        found.push(secret.clone());
                    }
                    _ => collect_secrets(field, found),
                }
            }
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redaction() -> AdminRedaction {
        let request = serde_json::json!({
            "account": {
                "sync": {"type": "imap", "password_ref": "mxr/work-imap", "password": "hunter22"},
                "send": {"type": "smtp", "password_ref": "mxr/work-smtp"}
            }
        });
        let mut found = Vec::new();
        collect_secrets(&request, &mut found);
        AdminRedaction::new(found)
    }

    #[test]
    fn admin_errors_keep_the_reason_and_drop_host_paths_and_secret_refs() {
        let redaction = redaction();
        let keychain = mxr_config::gmail_oauth_keychain_service();
        let message = format!(
            "Keychain lookup for mxr/work-imap failed in {keychain}; wrote /Users/owner/.config/mxr/config.toml and C:\\Users\\owner\\mxr.toml (password hunter22)"
        );
        let redacted = redaction.text(&message);
        assert_eq!(
            redacted,
            "Keychain lookup for <secret ref> failed in <secret ref>; wrote <host path> and <host path> (password <secret ref>)"
        );
        assert_eq!(
            redaction.text("Connection refused by imap.example.com:993"),
            "Connection refused by imap.example.com:993"
        );
        assert_eq!(
            redaction.text("Session at https://jmap.example.com/session failed"),
            "Session at https://jmap.example.com/session failed"
        );
        assert_eq!(
            redaction.text("Config at ~/.config/mxr/config.toml"),
            "Config at <host path>"
        );
    }

    #[test]
    fn admin_error_details_and_account_steps_are_redacted() {
        let redaction = redaction();
        let response = redaction.error(Response::Error {
            message: "Could not read /var/lib/mxr/secret.json".into(),
            kind: mxr_protocol::IpcErrorKind::InvalidRequest,
            code: "account_test_failed".into(),
            retryable: false,
            details: Some(serde_json::json!({"ref": "mxr/work-smtp", "port": 587})),
        });
        let Response::Error {
            message,
            code,
            details,
            ..
        } = response
        else {
            panic!("expected an error");
        };
        assert_eq!(message, "Could not read <host path>");
        assert_eq!(code, "account_test_failed");
        assert_eq!(
            details,
            Some(serde_json::json!({"ref": "<secret ref>", "port": 587}))
        );
        let mut data = ResponseData::AccountOperation {
            result: mxr_protocol::AccountOperationResult {
                ok: false,
                saved: false,
                summary: "Saved to /Users/owner/.config/mxr/config.toml".into(),
                save: None,
                auth: Some(mxr_protocol::AccountOperationStep {
                    ok: false,
                    detail: "No password stored under mxr/work-imap".into(),
                }),
                sync: None,
                send: None,
                device_code_url: None,
                device_code_user_code: None,
                tls_cert_sha256: None,
            },
        };
        redaction.data(&mut data);
        let ResponseData::AccountOperation { result } = data else {
            panic!("expected an account operation");
        };
        assert_eq!(result.summary, "Saved to <host path>");
        assert_eq!(
            result.auth.expect("auth step").detail,
            "No password stored under <secret ref>"
        );
    }
}
