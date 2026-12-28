#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

pub mod config;

use async_trait::async_trait;
use config::{is_loopback_ip, CertFingerprint, SmtpConfig, SmtpError, TlsMode};
use lettre::transport::smtp::authentication::{Credentials, DEFAULT_MECHANISMS};
use lettre::transport::smtp::client::{AsyncSmtpConnection, Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mxr_core::error::MxrError;
use mxr_core::provider::MailSendProvider;
use mxr_core::types::{Address, Draft, SendReceipt};
use mxr_outbound::attachments::{
    load_attachment_paths_async, load_inline_assets_async, LoadedAttachment,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SMTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

pub struct SmtpSendProvider {
    config: SmtpConfig,
    #[cfg(test)]
    test_sender: Option<std::sync::Arc<dyn TestSender>>,
}

impl SmtpSendProvider {
    pub fn new(config: SmtpConfig) -> Self {
        Self {
            config,
            #[cfg(test)]
            test_sender: None,
        }
    }

    #[cfg(test)]
    fn with_test_sender(config: SmtpConfig, test_sender: std::sync::Arc<dyn TestSender>) -> Self {
        Self {
            config,
            test_sender: Some(test_sender),
        }
    }

    pub async fn test_connection(&self) -> Result<(), SmtpError> {
        #[cfg(test)]
        if let Some(sender) = &self.test_sender {
            return sender.test_connection().await.map_err(SmtpError::Transport);
        }

        if self.uses_direct_connection() {
            let mut conn = self.open_direct_connection().await?;
            let connected = conn.test_connected().await;
            let _ = conn.quit().await;
            return if connected {
                Ok(())
            } else {
                Err(SmtpError::Transport(
                    "SMTP server failed NOOP health check".into(),
                ))
            };
        }

        let transport = self.build_transport()?;
        let ok = transport
            .test_connection()
            .await
            .map_err(|e| SmtpError::Transport(e.to_string()))?;
        if ok {
            Ok(())
        } else {
            Err(SmtpError::Transport(
                "SMTP server failed NOOP health check".into(),
            ))
        }
    }

    fn connect_host(&self) -> &str {
        let trimmed = self.config.host.trim();
        trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(trimmed)
    }

    fn uses_direct_connection(&self) -> bool {
        self.config.resolved_tls_mode() == TlsMode::None || self.config.tls_cert_sha256.is_some()
    }

    fn resolve_credentials(&self) -> Result<Option<Credentials>, SmtpError> {
        if self.config.auth_required {
            let password = self.config.resolve_password()?;
            Ok(Some(Credentials::new(
                self.config.username.clone(),
                password,
            )))
        } else {
            Ok(None)
        }
    }

    fn build_pinned_tls_parameters(&self) -> Result<TlsParameters, SmtpError> {
        TlsParameters::builder(self.connect_host().to_string())
            .dangerous_accept_invalid_certs(true)
            .dangerous_accept_invalid_hostnames(true)
            .build()
            .map_err(|e| SmtpError::Transport(e.to_string()))
    }

    async fn verify_pinned_certificate(
        &self,
        conn: &mut AsyncSmtpConnection,
        expected: CertFingerprint,
    ) -> Result<(), SmtpError> {
        let der = match conn.peer_certificate() {
            Ok(der) => der,
            Err(error) => {
                conn.abort().await;
                return Err(SmtpError::Transport(format!(
                    "reading SMTP server certificate: {error}"
                )));
            }
        };
        let actual = CertFingerprint::of_der(&der);
        if !actual.matches(&expected) {
            conn.abort().await;
            return Err(SmtpError::Transport(format!(
                "the certificate presented by {}:{} (SHA-256 {actual}) does not match \
                 tls_cert_sha256 ({expected})",
                self.config.host, self.config.port
            )));
        }
        Ok(())
    }

    async fn open_direct_connection(&self) -> Result<AsyncSmtpConnection, SmtpError> {
        self.config.validate()?;
        let tls_mode = self.config.resolved_tls_mode();
        let pin = self.config.pinned_fingerprint()?;
        let host = self.connect_host();
        let hello_name = ClientId::default();

        let mut conn = match tls_mode {
            TlsMode::None => {
                let tcp = tokio::time::timeout(
                    SMTP_CONNECT_TIMEOUT,
                    tokio::net::TcpStream::connect((host, self.config.port)),
                )
                .await
                .map_err(|_| SmtpError::Transport("SMTP connection timed out".into()))?
                .map_err(|e| SmtpError::Transport(e.to_string()))?;
                let _ = tcp.set_nodelay(true);
                if self.config.auth_required {
                    let peer = tcp
                        .peer_addr()
                        .map_err(|e| SmtpError::Transport(e.to_string()))?;
                    if !is_loopback_ip(peer.ip()) {
                        return Err(SmtpError::Transport(format!(
                            "refusing plaintext SMTP auth: {} resolved to {}, which is not a loopback address",
                            self.config.host,
                            peer.ip()
                        )));
                    }
                }
                AsyncSmtpConnection::connect_with_transport(Box::new(tcp), &hello_name)
                    .await
                    .map_err(|e| SmtpError::Transport(e.to_string()))?
            }
            TlsMode::Implicit => {
                let expected = pin.ok_or_else(|| {
                    SmtpError::Transport(
                        "direct implicit TLS connection requires a certificate pin".into(),
                    )
                })?;
                let tls_params = self.build_pinned_tls_parameters()?;
                let mut conn = AsyncSmtpConnection::connect_tokio1(
                    (host, self.config.port),
                    Some(SMTP_CONNECT_TIMEOUT),
                    &hello_name,
                    Some(tls_params),
                    None,
                )
                .await
                .map_err(|e| SmtpError::Transport(e.to_string()))?;
                self.verify_pinned_certificate(&mut conn, expected).await?;
                conn
            }
            TlsMode::Starttls => {
                let expected = pin.ok_or_else(|| {
                    SmtpError::Transport(
                        "direct STARTTLS connection requires a certificate pin".into(),
                    )
                })?;
                let tls_params = self.build_pinned_tls_parameters()?;
                let mut conn = AsyncSmtpConnection::connect_tokio1(
                    (host, self.config.port),
                    Some(SMTP_CONNECT_TIMEOUT),
                    &hello_name,
                    None,
                    None,
                )
                .await
                .map_err(|e| SmtpError::Transport(e.to_string()))?;
                if let Err(error) = conn.starttls(tls_params, &hello_name).await {
                    conn.abort().await;
                    return Err(SmtpError::Transport(error.to_string()));
                }
                self.verify_pinned_certificate(&mut conn, expected).await?;
                conn
            }
        };

        if let Some(creds) = self.resolve_credentials()? {
            if let Err(error) = conn.auth(DEFAULT_MECHANISMS, &creds).await {
                conn.abort().await;
                return Err(SmtpError::Transport(error.to_string()));
            }
        }

        Ok(conn)
    }

    fn build_transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>, SmtpError> {
        self.config.validate()?;
        let tls_mode = self.config.resolved_tls_mode();
        let host = self.connect_host();
        let tls_params = TlsParameters::new(host.to_string())
            .map_err(|e| SmtpError::Transport(e.to_string()))?;
        let tls = match tls_mode {
            TlsMode::Implicit => Tls::Wrapper(tls_params),
            TlsMode::Starttls => Tls::Required(tls_params),
            TlsMode::None => {
                return Err(SmtpError::Transport(
                    "plaintext SMTP uses direct loopback-verified connections".into(),
                ));
            }
        };
        let builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(self.config.port)
            .tls(tls);

        let transport = match self.resolve_credentials()? {
            Some(creds) => builder.credentials(creds).build(),
            None => builder.build(),
        };

        Ok(transport)
    }

    async fn deliver_message(&self, message: lettre::Message) -> Result<(), mxr_core::SendFailure> {
        if self.uses_direct_connection() {
            let mut conn = self.open_direct_connection().await.map_err(|e| {
                mxr_core::SendFailure::NotAccepted(MxrError::Provider(e.to_string()))
            })?;
            let formatted = message.formatted();
            let result = conn.send(message.envelope(), &formatted).await;
            let _ = conn.quit().await;
            result.map_err(|e| classify_smtp_send_failure(&e))?;
            return Ok(());
        }

        let transport = self
            .build_transport()
            .map_err(|e| mxr_core::SendFailure::NotAccepted(MxrError::Provider(e.to_string())))?;
        transport
            .send(message)
            .await
            .map_err(|e| classify_smtp_send_failure(&e))?;
        Ok(())
    }
}

#[async_trait]
impl MailSendProvider for SmtpSendProvider {
    fn name(&self) -> &str {
        "smtp"
    }

    async fn send(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> std::result::Result<SendReceipt, MxrError> {
        self.send_classified(draft, from, rfc2822_message_id)
            .await
            .map_err(mxr_core::SendFailure::into_error)
    }

    async fn send_classified(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> Result<SendReceipt, mxr_core::SendFailure> {
        let attachments = load_attachments(&draft.attachments)
            .await
            .map_err(mxr_core::SendFailure::NotAccepted)?;
        let inline_assets = load_inline_assets_async(&draft.inline_assets)
            .await
            .map_err(|e| {
                mxr_core::SendFailure::NotAccepted(MxrError::Provider(format!(
                    "Failed to load inline assets: {e}"
                )))
            })?;
        let started_at = Instant::now();
        let message = mxr_outbound::email::build_message_with_id_and_parts(
            draft,
            from,
            false,
            &attachments,
            &inline_assets,
            rfc2822_message_id,
        )
        .map_err(|e| {
            mxr_core::SendFailure::NotAccepted(MxrError::Provider(format!(
                "Failed to build message: {e}"
            )))
        })?;
        tracing::trace!(
            attachment_count = attachments.len(),
            elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
            "smtp message build completed"
        );

        #[cfg(test)]
        if let Some(sender) = &self.test_sender {
            sender.send(message).await.map_err(|e| {
                mxr_core::SendFailure::Unknown(MxrError::Provider(format!("SMTP send failed: {e}")))
            })?;
            return Ok(SendReceipt {
                provider_message_id: None,
                sent_at: chrono::Utc::now(),
                rfc2822_message_id: rfc2822_message_id.to_string(),
            });
        }

        self.deliver_message(message).await?;

        Ok(SendReceipt {
            provider_message_id: None,
            sent_at: chrono::Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }

    async fn send_calendar_reply(
        &self,
        reply: &mxr_core::CalendarReplyMessage,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> Result<SendReceipt, MxrError> {
        let message = mxr_outbound::email::build_calendar_reply_message_with_id(
            reply,
            from,
            rfc2822_message_id,
        )
        .map_err(|e| MxrError::Provider(format!("Failed to build calendar reply: {e}")))?;

        #[cfg(test)]
        if let Some(sender) = &self.test_sender {
            sender
                .send(message)
                .await
                .map_err(|e| MxrError::Provider(format!("SMTP send failed: {e}")))?;
            return Ok(SendReceipt {
                provider_message_id: None,
                sent_at: chrono::Utc::now(),
                rfc2822_message_id: rfc2822_message_id.to_string(),
            });
        }

        self.deliver_message(message)
            .await
            .map_err(mxr_core::SendFailure::into_error)?;

        Ok(SendReceipt {
            provider_message_id: None,
            sent_at: chrono::Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }
}

/// Transient (4xx) responses and timeouts are worth retrying; permanent (5xx)
/// responses and everything else are hard failures.
fn is_retryable(is_transient: bool, is_timeout: bool) -> bool {
    is_transient || is_timeout
}

/// Map a send failure onto the core error taxonomy. Split out from
/// `classify_smtp_send_error` so the decision and message can be unit-tested
/// without a `lettre` error (which has no public constructor).
fn map_send_error(retryable: bool, error: impl std::fmt::Display) -> MxrError {
    if retryable {
        MxrError::RateLimited {
            retry_after_secs: 60,
            detail: None,
        }
    } else {
        MxrError::Provider(format!("SMTP send failed: {error}"))
    }
}

/// Classify a lettre SMTP send error so the daemon backs off on transient
/// failures (4xx / timeout) and hard-fails on permanent ones (5xx).
fn classify_smtp_send_error(e: &lettre::transport::smtp::Error) -> MxrError {
    map_send_error(is_retryable(e.is_transient(), e.is_timeout()), e)
}

fn classify_smtp_send_failure(e: &lettre::transport::smtp::Error) -> mxr_core::SendFailure {
    let mapped = classify_smtp_send_error(e);
    if e.is_client() || e.is_tls() {
        mxr_core::SendFailure::NotAccepted(mapped)
    } else {
        mxr_core::SendFailure::Unknown(mapped)
    }
}

async fn load_attachments(paths: &[PathBuf]) -> Result<Vec<LoadedAttachment>, MxrError> {
    let started_at = Instant::now();
    let attachments = load_attachment_paths_async(paths)
        .await
        .map_err(|error| MxrError::Provider(format!("Failed to load attachments: {error}")))?;

    tracing::trace!(
        attachment_count = attachments.len(),
        elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
        "smtp attachment load completed"
    );

    Ok(attachments)
}

#[cfg(test)]
#[async_trait]
trait TestSender: Send + Sync {
    async fn send(&self, message: lettre::Message) -> Result<(), String>;
    async fn test_connection(&self) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::DraftId;
    use mxr_core::types::{DraftContent, DraftIntent};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    fn test_draft() -> Draft {
        Draft {
            revision: Some(1),
            id: DraftId::new(),
            account_id: mxr_core::id::AccountId::new(),
            from: None,
            intent: DraftIntent::New,
            reply_headers: None,
            to: vec![Address {
                name: Some("Alice".into()),
                email: "alice@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Test Subject".into(),
            content: DraftContent::markdown("Hello **world**!"),
            managed_attachments: None,
            attachments: vec![],
            inline_assets: Vec::new(),
            inline_calendar_reply: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    #[derive(Debug, Clone)]
    struct RecordedMessage {
        formatted: String,
        envelope_from: Option<String>,
        envelope_to: Vec<String>,
    }

    #[derive(Default)]
    struct RecordedSender {
        messages: Mutex<Vec<RecordedMessage>>,
    }

    #[async_trait]
    impl TestSender for RecordedSender {
        async fn send(&self, message: lettre::Message) -> Result<(), String> {
            let envelope = message.envelope();
            self.messages.lock().unwrap().push(RecordedMessage {
                formatted: String::from_utf8(message.formatted()).unwrap(),
                envelope_from: envelope.from().map(ToString::to_string),
                envelope_to: envelope.to().iter().map(ToString::to_string).collect(),
            });
            Ok(())
        }

        async fn test_connection(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn send_classification_keeps_pre_submission_failure_distinct() {
        let config = SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "unused".into(),
            false,
            true,
        );
        let provider = SmtpSendProvider::new(config);
        let mut draft = test_draft();
        draft
            .attachments
            .push(PathBuf::from("/nonexistent/mxr-s03-attachment"));
        assert!(matches!(
            provider
                .send_classified(
                    &draft,
                    &Address {
                        name: None,
                        email: "sender@example.com".into()
                    },
                    "<test@fake.local>"
                )
                .await,
            Err(mxr_core::SendFailure::NotAccepted(_))
        ));
    }

    #[tokio::test]
    async fn smtp_send_preserves_envelope_recipients_and_strips_bcc_header() {
        let sender = Arc::new(RecordedSender::default());
        let provider = SmtpSendProvider::with_test_sender(
            SmtpConfig::new(
                "smtp.example.com".into(),
                587,
                "me@example.com".into(),
                "mxr/test".into(),
                true,
                true,
            ),
            sender.clone(),
        );

        let mut draft = test_draft();
        draft.cc = vec![Address {
            name: Some("Carol".into()),
            email: "carol@example.com".into(),
        }];
        draft.bcc = vec![Address {
            name: Some("Hidden".into()),
            email: "hidden@example.com".into(),
        }];

        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };

        provider
            .send(&draft, &from, "<test-message@example.com>")
            .await
            .unwrap();

        let messages = sender.messages.lock().unwrap();
        assert_eq!(messages.len(), 1);
        let message = &messages[0];

        assert_eq!(message.envelope_from.as_deref(), Some("me@example.com"));
        assert_eq!(
            message.envelope_to,
            vec![
                "alice@example.com".to_string(),
                "carol@example.com".to_string(),
                "hidden@example.com".to_string(),
            ]
        );
        assert!(message
            .formatted
            .contains("To: Alice <alice@example.com>\r\n"));
        assert!(message
            .formatted
            .contains("Cc: Carol <carol@example.com>\r\n"));
        assert!(!message.formatted.contains("\r\nBcc:"));
        assert!(message
            .formatted
            .contains("Content-Type: multipart/alternative"));
        assert!(message.formatted.contains("Hello **world**!"));
        assert!(message.formatted.contains("<strong>world</strong>"));
    }

    #[tokio::test]
    async fn smtp_send_loads_attachments_on_async_path() {
        let sender = Arc::new(RecordedSender::default());
        let provider = SmtpSendProvider::with_test_sender(
            SmtpConfig::new(
                "smtp.example.com".into(),
                587,
                "me@example.com".into(),
                "mxr/test".into(),
                true,
                true,
            ),
            sender.clone(),
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        std::fs::write(&path, "hello attachment").unwrap();

        let mut draft = test_draft();
        draft.attachments = vec![path];

        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };

        provider
            .send(&draft, &from, "<test-attachment@example.com>")
            .await
            .unwrap();

        let messages = sender.messages.lock().unwrap();
        let message = &messages[0].formatted;
        assert!(message.contains("multipart/mixed"));
        assert!(message.contains("note.txt"));
    }

    #[tokio::test]
    async fn loopback_plaintext_smtp_auth_and_send_succeeds() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let saw_auth = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_auth_server = saw_auth.clone();

        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = tcp.into_split();
            let mut lines = BufReader::new(reader).lines();
            let _ = writer.write_all(b"220 local.test ESMTP\r\n").await;
            while let Ok(Some(line)) = lines.next_line().await {
                if line.starts_with("EHLO ") {
                    let _ = writer
                        .write_all(b"250-local.test\r\n250-AUTH PLAIN\r\n250 8BITMIME\r\n")
                        .await;
                } else if line.starts_with("AUTH PLAIN ") {
                    saw_auth_server.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = writer.write_all(b"235 Authentication successful\r\n").await;
                } else if line.starts_with("MAIL FROM:") || line.starts_with("RCPT TO:") {
                    let _ = writer.write_all(b"250 OK\r\n").await;
                } else if line == "DATA" {
                    let _ = writer
                        .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                        .await;
                    while let Ok(Some(body_line)) = lines.next_line().await {
                        if body_line == "." {
                            break;
                        }
                    }
                    let _ = writer.write_all(b"250 Queued\r\n").await;
                } else if line == "QUIT" {
                    let _ = writer.write_all(b"221 Bye\r\n").await;
                    break;
                }
            }
        });

        let config = SmtpConfig::new(
            "127.0.0.1".into(),
            port,
            "me@example.com".into(),
            "mxr/test".into(),
            true,
            false,
        )
        .with_tls_mode(Some(TlsMode::None))
        .with_password("secret".into());
        let provider = SmtpSendProvider::new(config);
        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };
        provider
            .send_classified(&test_draft(), &from, "<loopback-plain@example.com>")
            .await
            .unwrap();
        assert!(saw_auth.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn starttls_missing_is_refused_as_not_accepted_without_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let saw_auth = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_auth_server = saw_auth.clone();

        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = tcp.into_split();
            let mut lines = BufReader::new(reader).lines();
            let _ = writer.write_all(b"220 local.test ESMTP\r\n").await;
            while let Ok(Some(line)) = lines.next_line().await {
                if line.starts_with("EHLO ") {
                    let _ = writer
                        .write_all(b"250-local.test\r\n250 AUTH PLAIN\r\n")
                        .await;
                } else if line.starts_with("AUTH ") {
                    saw_auth_server.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = writer.write_all(b"235 OK\r\n").await;
                } else if line == "QUIT" {
                    let _ = writer.write_all(b"221 Bye\r\n").await;
                    break;
                }
            }
        });

        let pin = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let config = SmtpConfig::new(
            "127.0.0.1".into(),
            port,
            "me@example.com".into(),
            "mxr/test".into(),
            true,
            true,
        )
        .with_tls_mode(Some(TlsMode::Starttls))
        .with_tls_cert_sha256(Some(pin.into()))
        .with_password("secret".into());
        let provider = SmtpSendProvider::new(config);
        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };
        let result = provider
            .send_classified(&test_draft(), &from, "<striptls@example.com>")
            .await;
        assert!(matches!(result, Err(mxr_core::SendFailure::NotAccepted(_))));
        assert!(
            !saw_auth.load(std::sync::atomic::Ordering::SeqCst),
            "credentials must never be sent after STARTTLS downgrade"
        );
    }

    #[test]
    fn is_retryable_covers_transient_timeout_and_permanent() {
        assert!(is_retryable(true, false));
        assert!(is_retryable(false, true));
        assert!(is_retryable(true, true));
        assert!(!is_retryable(false, false));
    }

    #[test]
    fn map_send_error_maps_transient_to_rate_limited_and_permanent_to_provider() {
        assert!(matches!(
            map_send_error(true, "transient boom"),
            MxrError::RateLimited {
                retry_after_secs: 60,
                ..
            }
        ));
        assert!(matches!(
            map_send_error(false, "permanent boom"),
            MxrError::Provider(msg) if msg == "SMTP send failed: permanent boom"
        ));
    }

    struct FailingSender;

    #[async_trait]
    impl TestSender for FailingSender {
        async fn send(&self, _message: lettre::Message) -> Result<(), String> {
            Err("simulated transport failure".into())
        }

        async fn test_connection(&self) -> Result<(), String> {
            Err("simulated health check failure".into())
        }
    }

    fn sample_calendar_reply() -> mxr_core::CalendarReplyMessage {
        mxr_core::CalendarReplyMessage {
            to: Address {
                name: Some("Organizer".into()),
                email: "organizer@example.com".into(),
            },
            subject: "Accepted: Standup".into(),
            body_text: "I will attend.".into(),
            ics: "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REPLY\r\nEND:VCALENDAR\r\n".into(),
        }
    }

    #[tokio::test]
    async fn smtp_provider_reports_name_test_connection_and_calendar_reply_paths() {
        let sender = Arc::new(RecordedSender::default());
        let ok_provider = SmtpSendProvider::with_test_sender(
            SmtpConfig::new(
                "[::1]".into(),
                587,
                "me@example.com".into(),
                "mxr/test".into(),
                false,
                true,
            ),
            sender.clone(),
        );
        assert_eq!(ok_provider.name(), "smtp");
        assert_eq!(ok_provider.connect_host(), "::1");
        ok_provider
            .test_connection()
            .await
            .expect("test sender connection succeeds");

        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };
        let receipt = ok_provider
            .send_calendar_reply(&sample_calendar_reply(), &from, "<cal-reply@example.com>")
            .await
            .expect("calendar reply via test sender");
        assert_eq!(receipt.rfc2822_message_id, "<cal-reply@example.com>");
        assert_eq!(sender.messages.lock().expect("lock").len(), 1);

        let failing_provider = SmtpSendProvider::with_test_sender(
            SmtpConfig::new(
                "smtp.example.com".into(),
                587,
                "me@example.com".into(),
                "mxr/test".into(),
                false,
                true,
            ),
            Arc::new(FailingSender),
        );
        let conn_err = failing_provider
            .test_connection()
            .await
            .expect_err("failing sender test_connection");
        assert!(matches!(conn_err, SmtpError::Transport(msg) if msg.contains("health check")));

        let send_err = failing_provider
            .send_classified(&test_draft(), &from, "<fail@example.com>")
            .await
            .expect_err("failing sender send");
        assert!(matches!(send_err, mxr_core::SendFailure::Unknown(_)));

        let cal_err = failing_provider
            .send_calendar_reply(&sample_calendar_reply(), &from, "<cal-fail@example.com>")
            .await
            .expect_err("failing sender calendar reply");
        assert!(matches!(cal_err, MxrError::Provider(msg) if msg.contains("simulated transport")));
    }

    #[tokio::test]
    async fn send_classified_rejects_missing_inline_assets_and_unbuildable_from() {
        let provider = SmtpSendProvider::new(SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "unused".into(),
            false,
            true,
        ));
        let valid_from = Address {
            name: None,
            email: "sender@example.com".into(),
        };

        let mut missing_inline = test_draft();
        missing_inline.inline_assets.push(mxr_core::InlineAsset {
            cid: "logo@example.com".into(),
            path: PathBuf::from("/nonexistent/mxr-missing-inline.png"),
        });
        let inline_err = provider
            .send_classified(&missing_inline, &valid_from, "<inline@example.com>")
            .await
            .expect_err("missing inline asset must fail before submission");
        assert!(matches!(
            inline_err,
            mxr_core::SendFailure::NotAccepted(MxrError::Provider(msg)) if msg.contains("inline assets")
        ));

        let bad_from = Address {
            name: None,
            email: "not a valid address".into(),
        };
        let build_err = provider
            .send_classified(&test_draft(), &bad_from, "<bad-from@example.com>")
            .await
            .expect_err("invalid sender must fail before submission");
        assert!(matches!(
            build_err,
            mxr_core::SendFailure::NotAccepted(MxrError::Provider(msg)) if msg.contains("build message")
        ));

        let cal_build_err = provider
            .send_calendar_reply(&sample_calendar_reply(), &bad_from, "<bad-cal@example.com>")
            .await
            .expect_err("invalid calendar sender must fail");
        assert!(matches!(
            cal_build_err,
            MxrError::Provider(msg) if msg.contains("build calendar reply")
        ));
    }

    #[tokio::test]
    async fn build_transport_constructs_implicit_and_starttls_and_rejects_plaintext_or_invalid_config(
    ) {
        let implicit_auth = SmtpSendProvider::new(
            SmtpConfig::new(
                "smtp.example.com".into(),
                465,
                "user".into(),
                "mxr/test".into(),
                true,
                true,
            )
            .with_password("pw".into()),
        );
        let implicit_transport = implicit_auth
            .build_transport()
            .expect("implicit TLS transport builds");
        drop(implicit_transport);

        let starttls_no_auth = SmtpSendProvider::new(SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "mxr/test".into(),
            false,
            true,
        ));
        let starttls_transport = starttls_no_auth
            .build_transport()
            .expect("starttls transport builds");
        drop(starttls_transport);

        let plaintext = SmtpSendProvider::new(SmtpConfig::new(
            "127.0.0.1".into(),
            1025,
            "user".into(),
            "mxr/test".into(),
            false,
            false,
        ));
        let plain_err = plaintext
            .build_transport()
            .expect_err("plaintext must use direct connection");
        assert!(matches!(
            plain_err,
            SmtpError::Transport(msg) if msg.contains("direct loopback-verified")
        ));
    }

    #[tokio::test]
    async fn loopback_direct_connection_handles_noop_health_check_and_calendar_reply() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();

        tokio::spawn(async move {
            for idx in 0..3 {
                let (tcp, _) = listener.accept().await.expect("accept");
                let (reader, mut writer) = tcp.into_split();
                let mut lines = BufReader::new(reader).lines();
                let _ = writer.write_all(b"220 local.test ESMTP\r\n").await;
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.starts_with("EHLO ") {
                        let _ = writer
                            .write_all(b"250-local.test\r\n250 8BITMIME\r\n")
                            .await;
                    } else if line == "NOOP" {
                        if idx == 0 {
                            let _ = writer.write_all(b"250 OK\r\n").await;
                        } else {
                            let _ = writer.write_all(b"500 NOOP failed\r\n").await;
                        }
                    } else if line.starts_with("MAIL FROM:") || line.starts_with("RCPT TO:") {
                        let _ = writer.write_all(b"250 OK\r\n").await;
                    } else if line == "DATA" {
                        let _ = writer
                            .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                            .await;
                        while let Ok(Some(body_line)) = lines.next_line().await {
                            if body_line == "." {
                                break;
                            }
                        }
                        let _ = writer.write_all(b"250 Queued\r\n").await;
                    } else if line == "QUIT" {
                        let _ = writer.write_all(b"221 Bye\r\n").await;
                        break;
                    }
                }
            }
        });

        let provider = SmtpSendProvider::new(
            SmtpConfig::new(
                "127.0.0.1".into(),
                port,
                "me@example.com".into(),
                "mxr/test".into(),
                false,
                false,
            )
            .with_tls_mode(Some(TlsMode::None)),
        );
        provider
            .test_connection()
            .await
            .expect("250 NOOP passes health check");

        let noop_err = provider
            .test_connection()
            .await
            .expect_err("500 NOOP must fail health check");
        assert!(matches!(
            noop_err,
            SmtpError::Transport(msg) if msg.contains("NOOP health check")
        ));

        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };
        let receipt = provider
            .send_calendar_reply(&sample_calendar_reply(), &from, "<direct-cal@example.com>")
            .await
            .expect("direct loopback calendar reply");
        assert_eq!(receipt.rfc2822_message_id, "<direct-cal@example.com>");
    }

    #[tokio::test]
    async fn loopback_smtp_classifies_auth_failure_transient_450_and_permanent_550() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();

        tokio::spawn(async move {
            for mode in ["auth_fail", "transient", "permanent"] {
                let (tcp, _) = listener.accept().await.expect("accept");
                let (reader, mut writer) = tcp.into_split();
                let mut lines = BufReader::new(reader).lines();
                let _ = writer.write_all(b"220 local.test ESMTP\r\n").await;
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.starts_with("EHLO ") {
                        let _ = writer
                            .write_all(b"250-local.test\r\n250-AUTH PLAIN\r\n250 8BITMIME\r\n")
                            .await;
                    } else if line.starts_with("AUTH PLAIN ") {
                        if mode == "auth_fail" {
                            let _ = writer.write_all(b"535 Invalid credentials\r\n").await;
                            break;
                        }
                        let _ = writer.write_all(b"235 OK\r\n").await;
                    } else if line.starts_with("MAIL FROM:") {
                        let _ = writer.write_all(b"250 OK\r\n").await;
                    } else if line.starts_with("RCPT TO:") {
                        if mode == "transient" {
                            let _ = writer.write_all(b"450 Try again later\r\n").await;
                        } else {
                            let _ = writer.write_all(b"550 User unknown\r\n").await;
                        }
                    } else if line == "QUIT" {
                        let _ = writer.write_all(b"221 Bye\r\n").await;
                        break;
                    }
                }
            }
        });

        let from = Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        };

        let auth_provider = SmtpSendProvider::new(
            SmtpConfig::new(
                "127.0.0.1".into(),
                port,
                "me@example.com".into(),
                "mxr/test".into(),
                true,
                false,
            )
            .with_tls_mode(Some(TlsMode::None))
            .with_password("wrong".into()),
        );
        let auth_err = auth_provider
            .send_classified(&test_draft(), &from, "<auth-fail@example.com>")
            .await
            .expect_err("auth failure");
        assert!(matches!(auth_err, mxr_core::SendFailure::NotAccepted(_)));

        let no_auth_provider = SmtpSendProvider::new(
            SmtpConfig::new(
                "127.0.0.1".into(),
                port,
                "me@example.com".into(),
                "mxr/test".into(),
                false,
                false,
            )
            .with_tls_mode(Some(TlsMode::None)),
        );
        let transient_err = no_auth_provider
            .send_classified(&test_draft(), &from, "<transient@example.com>")
            .await
            .expect_err("450 transient failure");
        assert!(matches!(
            transient_err.into_error(),
            MxrError::RateLimited {
                retry_after_secs: 60,
                ..
            }
        ));

        let permanent_err = no_auth_provider
            .send_classified(&test_draft(), &from, "<permanent@example.com>")
            .await
            .expect_err("550 permanent failure");
        assert!(matches!(
            permanent_err,
            mxr_core::SendFailure::NotAccepted(MxrError::Provider(msg))
                | mxr_core::SendFailure::Unknown(MxrError::Provider(msg))
                if msg.contains("SMTP send failed")
        ));
    }
}
