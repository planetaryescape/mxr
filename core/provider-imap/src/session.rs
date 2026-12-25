#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use async_trait::async_trait;
use futures::{future::BoxFuture, TryStreamExt};
use std::sync::Arc;

use crate::config::ImapConfig;
use crate::error::ImapProviderError;
use crate::transport::{self, Greeting, ImapStream};
use crate::types::{
    FetchedMessage, FolderInfo, ImapAddress, ImapCapabilities, ImapEnvelope, MailboxInfo,
    NamespaceInfo, QresyncInfo,
};

pub type Result<T> = std::result::Result<T, ImapProviderError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GmailLabelStoreOp {
    Add,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GmailSystemLabel {
    Inbox,
    Sent,
    Junk,
    Important,
}

impl GmailSystemLabel {
    pub const fn wire_atom(self) -> &'static str {
        match self {
            Self::Inbox => "\\Inbox",
            Self::Sent => "\\Sent",
            Self::Junk => "\\Junk",
            Self::Important => "\\Important",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GmailLabelToken {
    System(GmailSystemLabel),
    User(String),
}

pub(crate) fn validate_gmail_label_token(token: &GmailLabelToken) -> Result<()> {
    match token {
        GmailLabelToken::System(_) => Ok(()),
        GmailLabelToken::User(name) => {
            if name.is_empty() || name.chars().any(char::is_control) {
                return Err(ImapProviderError::protocol_detail(format!(
                    "Refusing unsafe Gmail IMAP label {name:?}: labels must be non-empty and must not contain control characters"
                )));
            }
            Ok(())
        }
    }
}

pub(crate) fn format_uid_store_gmail_labels_command(
    uid_set: &str,
    op: GmailLabelStoreOp,
    labels: &[GmailLabelToken],
) -> Result<String> {
    if labels.is_empty() {
        return Err(ImapProviderError::protocol_detail(
            "X-GM-LABELS store requires at least one label".to_string(),
        ));
    }

    let mut formatted = Vec::with_capacity(labels.len());
    for token in labels {
        validate_gmail_label_token(token)?;
        match token {
            GmailLabelToken::System(system) => formatted.push(system.wire_atom().to_string()),
            GmailLabelToken::User(name) => {
                let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                formatted.push(format!("\"{escaped}\""));
            }
        }
    }

    let op_str = match op {
        GmailLabelStoreOp::Add => "+X-GM-LABELS.SILENT",
        GmailLabelStoreOp::Remove => "-X-GM-LABELS.SILENT",
    };

    Ok(format!(
        "UID STORE {uid_set} {op_str} ({})",
        formatted.join(" ")
    ))
}

#[async_trait]
pub trait ImapSession: Send {
    async fn capabilities(&mut self) -> Result<ImapCapabilities>;
    async fn enable(&mut self, capabilities: &[&str]) -> Result<()>;
    async fn namespace(&mut self) -> Result<Option<NamespaceInfo>>;
    async fn select(&mut self, mailbox: &str) -> Result<MailboxInfo>;
    async fn select_qresync(
        &mut self,
        mailbox: &str,
        uid_validity: u32,
        highest_modseq: u64,
        known_uids: &str,
    ) -> Result<QresyncInfo>;
    async fn uid_fetch(&mut self, uid_set: &str, query: &str) -> Result<Vec<FetchedMessage>>;
    /// `UID SEARCH <query>`. Used (with `ALL`) for the QRESYNC/CONDSTORE-less
    /// delta path so we can detect server-side deletions by diffing UIDs.
    async fn uid_search(&mut self, query: &str) -> Result<Vec<u32>>;
    async fn uid_store(&mut self, uid_set: &str, flags: &str) -> Result<()>;
    async fn uid_store_gmail_labels(
        &mut self,
        uid_set: &str,
        op: GmailLabelStoreOp,
        labels: &[GmailLabelToken],
    ) -> Result<()>;
    async fn uid_copy(&mut self, uid_set: &str, mailbox: &str) -> Result<()>;
    async fn uid_move(&mut self, uid_set: &str, mailbox: &str) -> Result<()>;
    /// `APPEND <mailbox> (<flags>) {len}` — file a rendered RFC822 message into
    /// `mailbox`. Returns the APPENDUID UID when the server surfaces it under
    /// UIDPLUS, else `Ok(None)`.
    async fn uid_append(
        &mut self,
        mailbox: &str,
        flags: &[&str],
        body: &[u8],
    ) -> Result<Option<u32>>;
    async fn uid_expunge(&mut self, uid_set: &str) -> Result<()>;
    async fn expunge(&mut self) -> Result<()>;
    async fn list_folders(&mut self) -> Result<Vec<FolderInfo>>;
    async fn create_mailbox(&mut self, mailbox: &str) -> Result<()>;
    async fn rename_mailbox(&mut self, old_mailbox: &str, new_mailbox: &str) -> Result<()>;
    async fn delete_mailbox(&mut self, mailbox: &str) -> Result<()>;
    async fn logout(&mut self) -> Result<()>;
}

#[async_trait]
pub trait ImapSessionFactory: Send + Sync {
    async fn create_session(&self) -> Result<Box<dyn ImapSession>>;

    /// Phase 3.1: open a dedicated IDLE watcher session for INBOX.
    /// Returns `Ok(None)` when the server doesn't advertise IDLE, when
    /// IDLE is feature-gated off, or when the factory is a mock that
    /// hasn't enabled IDLE for the test. Default: no IDLE.
    ///
    /// The watcher owns its own connection per RFC 2177 — IDLE blocks
    /// the session for the duration, so the daemon's regular sync
    /// session must stay separate.
    async fn create_idle_watcher(&self) -> Result<Option<Box<dyn mxr_core::IdleWatcher>>> {
        Ok(None)
    }
}

/// Stream used by async-imap (futures-based async IO): TLS, or a bare socket
/// for loopback bridges. See `transport` for when each is allowed.
type ImapTlsStream = ImapStream;

/// Upper bound on establishing an authenticated IMAP session (TCP connect +
/// TLS handshake + greeting + auth). None of those reads has an inherent
/// timeout, so a dead or half-open network would otherwise hang session
/// setup indefinitely — wedging whichever sync currently holds the
/// per-account provider lock.
pub(crate) const SESSION_SETUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Deadline for a single IMAP round trip — and, on streaming commands, an
/// *inactivity* bound on the next response item (each arriving item resets
/// it), so large-but-progressing transfers are never cut off while a dead
/// connection mid-sync fails fast instead of wedging the sync that holds
/// the per-account provider lock.
const COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Deadline for commands that can legitimately run long on big mailboxes
/// or slow servers without exposing per-item progress we could reset on:
/// `SELECT (QRESYNC)` streams one line per changed/vanished message since
/// the stored MODSEQ, and `STATUS` may force the server to recompute
/// UNSEEN over a large mailbox. Still bounded so a dead connection cannot
/// wedge the sync indefinitely.
const SLOW_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Deadline for APPEND, which uploads an entire message in one command.
/// Scaled by size so a large-but-progressing upload on a slow uplink is
/// not cut off (base 300s + 1s per 64 KiB ≈ tolerates ~0.5 Mbps), while
/// remaining a hard bound for dead connections.
fn append_timeout(body_len: usize) -> std::time::Duration {
    std::time::Duration::from_secs(300 + (body_len / 65_536) as u64)
}

fn command_timeout_error(what: &str, limit: std::time::Duration) -> ImapProviderError {
    ImapProviderError::Timeout(format!("IMAP {what} timed out after {limit:?}"))
}

/// Bound a whole command future. A timeout leaves the connection in an
/// unknown protocol state; callers must not keep using the session after
/// an error (all call sites open a session per operation and drop it on
/// failure, which closes the socket).
pub(crate) async fn bounded<T>(
    what: &str,
    limit: std::time::Duration,
    fut: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| command_timeout_error(what, limit))?
}

async fn bounded_imap<T>(
    what: &str,
    limit: std::time::Duration,
    fut: impl std::future::Future<Output = std::result::Result<T, async_imap::error::Error>>,
) -> Result<std::result::Result<T, async_imap::error::Error>> {
    tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| command_timeout_error(what, limit))
}

/// Collect a response stream with `limit` applied per item rather than in
/// total: progress resets the clock, stalls fail fast.
async fn collect_bounded<S, T, E>(
    what: &str,
    limit: std::time::Duration,
    stream: S,
) -> Result<Vec<T>>
where
    S: futures::Stream<Item = std::result::Result<T, E>>,
    E: std::fmt::Display,
{
    let mut stream = std::pin::pin!(stream);
    let mut items = Vec::new();
    loop {
        match tokio::time::timeout(limit, stream.try_next()).await {
            Err(_) => return Err(command_timeout_error(what, limit)),
            Ok(Ok(Some(item))) => items.push(item),
            Ok(Ok(None)) => return Ok(items),
            Ok(Err(e)) => return Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }
}

struct AnonymousAuthenticator;

impl async_imap::Authenticator for AnonymousAuthenticator {
    type Response = &'static [u8];

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        b""
    }
}

/// SASL XOAUTH2 authenticator for OAuth2-based IMAP login (RFC 7628 / Google protocol).
/// Used by Outlook/Exchange and Gmail IMAP when authenticating with OAuth2 tokens.
pub struct XOAuth2Authenticator {
    user: String,
    access_token: String,
}

impl async_imap::Authenticator for XOAuth2Authenticator {
    type Response = Vec<u8>;

    fn process(&mut self, _challenge: &[u8]) -> Vec<u8> {
        // async-imap base64-encodes this before sending, so we return raw bytes.
        format!(
            "user={}\x01auth=Bearer {}\x01\x01",
            self.user, self.access_token
        )
        .into_bytes()
    }
}

type TokenFn = Arc<dyn Fn() -> BoxFuture<'static, anyhow::Result<String>> + Send + Sync>;

/// IMAP session factory that authenticates using XOAUTH2.
/// Accepts any async token-fetching callback, decoupled from the OAuth2 provider.
pub struct XOAuth2ImapSessionFactory {
    host: String,
    port: u16,
    username: String,
    token_fn: TokenFn,
}

impl XOAuth2ImapSessionFactory {
    pub fn new(host: String, port: u16, username: String, token_fn: TokenFn) -> Self {
        Self {
            host,
            port,
            username,
            token_fn,
        }
    }
}

#[async_trait]
impl ImapSessionFactory for XOAuth2ImapSessionFactory {
    async fn create_session(&self) -> Result<Box<dyn ImapSession>> {
        bounded(
            "XOAUTH2 session setup",
            SESSION_SETUP_TIMEOUT,
            self.create_session_inner(),
        )
        .await
    }
}

impl XOAuth2ImapSessionFactory {
    async fn create_session_inner(&self) -> Result<Box<dyn ImapSession>> {
        let access_token = (self.token_fn)()
            .await
            .map_err(|e| ImapProviderError::Auth(format!("token fetch failed: {e}")))?;

        let tcp = transport::tcp_connect(&self.host, self.port).await?;

        let tls = async_native_tls::TlsConnector::new();
        let tls_stream = tls
            .connect(&self.host, tcp)
            .await
            .map_err(|e| ImapProviderError::Connection(e.to_string()))?;

        let mut client = async_imap::Client::new(ImapStream::Tls(tls_stream));
        let greeting = client
            .read_response()
            .await
            .ok_or_else(|| ImapProviderError::Connection("no greeting from server".into()))?
            .map_err(|e| ImapProviderError::Connection(e.to_string()))?;

        let session = match greeting.parsed() {
            async_imap::imap_proto::Response::Data {
                status: async_imap::imap_proto::Status::PreAuth,
                ..
            } => client.into_session(),
            _ => {
                let authenticator = XOAuth2Authenticator {
                    user: self.username.clone(),
                    access_token,
                };
                client
                    .authenticate("XOAUTH2", authenticator)
                    .await
                    .map_err(|(e, _)| ImapProviderError::Auth(e.to_string()))?
            }
        };

        Ok(Box::new(RealImapSession {
            session,
            utf8_accept_enabled: false,
        }))
    }
}

pub struct RealImapSessionFactory {
    config: ImapConfig,
}

impl RealImapSessionFactory {
    pub fn new(config: ImapConfig) -> Self {
        Self { config }
    }
}

impl RealImapSessionFactory {
    /// Phase 3.1: open a fresh, authenticated `async_imap::Session` for
    /// either the regular sync path or a dedicated IDLE watcher.
    /// Centralised so the IDLE path doesn't drift from the sync path
    /// auth-wise (TLS, PREAUTH, ANONYMOUS, fallback LOGIN).
    async fn open_authenticated_session(&self) -> Result<async_imap::Session<ImapTlsStream>> {
        bounded(
            "session setup",
            SESSION_SETUP_TIMEOUT,
            self.open_authenticated_session_inner(),
        )
        .await
    }

    async fn open_authenticated_session_inner(&self) -> Result<async_imap::Session<ImapTlsStream>> {
        let (client, greeting) = transport::connect(&self.config).await?;

        let session = match greeting {
            Greeting::PreAuth => client.into_session(),
            Greeting::Ready if self.config.auth_required => {
                let password = self.config.resolve_password()?;
                client
                    .login(&self.config.username, &password)
                    .await
                    .map_err(|e| ImapProviderError::Auth(e.0.to_string()))?
            }
            Greeting::Ready => match client
                .authenticate("ANONYMOUS", AnonymousAuthenticator)
                .await
            {
                Ok(session) => session,
                Err((_, client)) => {
                    let fallback_username = if self.config.username.trim().is_empty() {
                        "anonymous".to_string()
                    } else {
                        self.config.username.clone()
                    };
                    let fallback_password = if !self.config.username.trim().is_empty()
                        && !self.config.password_ref.trim().is_empty()
                    {
                        self.config
                            .resolve_password()
                            .unwrap_or_else(|_| "anonymous".to_string())
                    } else {
                        "anonymous".to_string()
                    };
                    client
                        .login(&fallback_username, &fallback_password)
                        .await
                        .map_err(|e| ImapProviderError::Auth(e.0.to_string()))?
                }
            },
        };
        Ok(session)
    }
    async fn create_session_inner(&self) -> Result<Box<dyn ImapSession>> {
        let (client, greeting) = transport::connect(&self.config).await?;

        let session = match greeting {
            Greeting::PreAuth => client.into_session(),
            Greeting::Ready if self.config.auth_required => {
                let password = self.config.resolve_password()?;
                client
                    .login(&self.config.username, &password)
                    .await
                    .map_err(|e| ImapProviderError::Auth(e.0.to_string()))?
            }
            Greeting::Ready => match client
                .authenticate("ANONYMOUS", AnonymousAuthenticator)
                .await
            {
                Ok(session) => session,
                Err((anonymous_error, client)) => {
                    let fallback_username = if self.config.username.trim().is_empty() {
                        "anonymous".to_string()
                    } else {
                        self.config.username.clone()
                    };
                    let fallback_password = if !self.config.username.trim().is_empty()
                        && !self.config.password_ref.trim().is_empty()
                    {
                        self.config
                            .resolve_password()
                            .unwrap_or_else(|_| "anonymous".to_string())
                    } else {
                        "anonymous".to_string()
                    };

                    match client.login(&fallback_username, &fallback_password).await {
                        Ok(session) => session,
                        Err((login_error, client)) => {
                            let mut session = client.into_session();
                            let names = session
                                .list(Some(""), Some("*"))
                                .await
                                .map_err(|probe_error| {
                                    ImapProviderError::Auth(format!(
                                        "IMAP auth is disabled, but the server neither sent PREAUTH, accepted AUTHENTICATE ANONYMOUS, accepted fallback LOGIN, nor allowed unauthenticated LIST. ANONYMOUS failed with: {anonymous_error}; LOGIN failed with: {login_error}; LIST failed with: {probe_error}"
                                    ))
                                })?;
                            let _: Vec<_> =
                                names.try_collect().await.map_err(|probe_error| {
                                    ImapProviderError::Auth(format!(
                                        "IMAP auth is disabled, but the server neither sent PREAUTH, accepted AUTHENTICATE ANONYMOUS, accepted fallback LOGIN, nor completed unauthenticated LIST. ANONYMOUS failed with: {anonymous_error}; LOGIN failed with: {login_error}; LIST failed with: {probe_error}"
                                    ))
                                })?;
                            session
                        }
                    }
                }
            },
        };

        Ok(Box::new(RealImapSession {
            session,
            utf8_accept_enabled: false,
        }))
    }
}

#[async_trait]
impl ImapSessionFactory for RealImapSessionFactory {
    async fn create_session(&self) -> Result<Box<dyn ImapSession>> {
        bounded(
            "session setup",
            SESSION_SETUP_TIMEOUT,
            self.create_session_inner(),
        )
        .await
    }

    async fn create_idle_watcher(&self) -> Result<Option<Box<dyn mxr_core::IdleWatcher>>> {
        let mut session = self.open_authenticated_session().await?;

        let caps = bounded("CAPABILITY (idle setup)", COMMAND_TIMEOUT, async {
            session
                .capabilities()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        if !caps.has_str("IDLE") {
            let _ = bounded("LOGOUT (idle setup)", COMMAND_TIMEOUT, async {
                session
                    .logout()
                    .await
                    .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
            })
            .await;
            return Ok(None);
        }

        bounded("SELECT (idle setup)", COMMAND_TIMEOUT, async {
            session
                .select("INBOX")
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;

        Ok(Some(Box::new(RealImapIdleWatcher::new(session))))
    }
}

/// Phase 3.1: real IMAP IDLE watcher. Owns a dedicated authenticated
/// session in IDLE-or-Selected state. `next_event` cycles through the
/// async-imap Handle lifecycle:
///   1. session.idle() → Handle (consumes Session)
///   2. handle.init().await sends IDLE
///   3. handle.wait_with_timeout(25min) waits for events
///   4. on Timeout we re-issue done()→idle()→init() to respect the
///      28-min RFC 2177 cap (servers drop silent IDLE connections).
///   5. on NewData we done()→Session and return Ok(()).
///
/// State is stored as exactly one of `session` or `handle` being
/// `Some` between calls; transitions use `Option::take()` to satisfy
/// async-imap's consume-on-state-change API.
struct RealImapIdleWatcher {
    session: Option<async_imap::Session<ImapTlsStream>>,
    handle: Option<async_imap::extensions::idle::Handle<ImapTlsStream>>,
}

impl RealImapIdleWatcher {
    fn new(session: async_imap::Session<ImapTlsStream>) -> Self {
        Self {
            session: Some(session),
            handle: None,
        }
    }

    /// Cap below the RFC 2177 28-minute server limit so we re-IDLE
    /// well before the server drops us.
    const IDLE_RESET_INTERVAL: std::time::Duration = std::time::Duration::from_secs(25 * 60);

    /// Move from session-state into init'd handle-state. Idempotent
    /// when already in handle-state.
    async fn ensure_idling(&mut self) -> Result<()> {
        if self.handle.is_some() {
            return Ok(());
        }
        let session = self.session.take().ok_or_else(|| {
            ImapProviderError::protocol_detail("idle watcher in invalid state".to_string())
        })?;
        let mut handle = session.idle();
        bounded("IDLE init", COMMAND_TIMEOUT, async {
            handle
                .init()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        self.handle = Some(handle);
        Ok(())
    }

    /// Send DONE to leave IDLE and recover the Session for the next
    /// cycle. Called both on user-set timeout (re-IDLE) and when we
    /// got a real notification.
    async fn done_idling(&mut self) -> Result<()> {
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };
        let session = bounded("IDLE done", COMMAND_TIMEOUT, async {
            handle
                .done()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        self.session = Some(session);
        Ok(())
    }
}

#[async_trait]
impl mxr_core::IdleWatcher for RealImapIdleWatcher {
    async fn next_event(&mut self) -> std::result::Result<(), mxr_core::MxrError> {
        loop {
            self.ensure_idling()
                .await
                .map_err(mxr_core::MxrError::from)?;
            let handle = self
                .handle
                .as_mut()
                .ok_or_else(|| mxr_core::MxrError::Provider("idle handle missing".to_string()))?;
            let (fut, _stop) = handle.wait_with_timeout(Self::IDLE_RESET_INTERVAL);
            let response = fut
                .await
                .map_err(|e| mxr_core::MxrError::Provider(e.to_string()))?;
            match response {
                async_imap::extensions::idle::IdleResponse::NewData(_) => {
                    self.done_idling().await.map_err(mxr_core::MxrError::from)?;
                    return Ok(());
                }
                async_imap::extensions::idle::IdleResponse::Timeout => {
                    // RFC 2177 cap reset. Re-issue IDLE and keep
                    self.done_idling().await.map_err(mxr_core::MxrError::from)?;
                    continue;
                }
                async_imap::extensions::idle::IdleResponse::ManualInterrupt => {
                    return Err(mxr_core::MxrError::Provider("IDLE interrupted".to_string()));
                }
            }
        }
    }
}

struct RealImapSession {
    session: async_imap::Session<ImapTlsStream>,
    utf8_accept_enabled: bool,
}

impl RealImapSession {
    fn encode_mailbox(&self, name: &str) -> String {
        if self.utf8_accept_enabled {
            name.to_string()
        } else {
            crate::mutf7::encode_mutf7(name)
        }
    }

    fn decode_mailbox(&self, name: &str) -> String {
        if self.utf8_accept_enabled {
            name.to_string()
        } else {
            crate::mutf7::decode_mutf7(name)
        }
    }

    fn legacy_wire_mailbox<'a>(&self, name: &'a str) -> Option<&'a str> {
        if self.utf8_accept_enabled || !name.is_ascii() || !name.contains('&') {
            return None;
        }
        let decoded = crate::mutf7::decode_mutf7(name);
        (decoded != name && crate::mutf7::encode_mutf7(&decoded) == name).then_some(name)
    }
}

impl RealImapSession {
    async fn run_to_ok(&mut self, what: &str, command: &str) -> Result<()> {
        bounded(what, COMMAND_TIMEOUT, async {
            self.session
                .run_command_and_check_ok(command)
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await
    }

    async fn uid_search_within(
        &mut self,
        query: &str,
        limit: std::time::Duration,
    ) -> Result<Vec<u32>> {
        bounded("UID SEARCH", limit, self.uid_search_to_tagged_ok(query)).await
    }

    async fn uid_search_to_tagged_ok(&mut self, query: &str) -> Result<Vec<u32>> {
        let id = self
            .session
            .run_command(format!("UID SEARCH {query}"))
            .await
            .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))?;

        let mut uids = Vec::new();
        while let Some(response) = self.session.read_response().await {
            let response =
                response.map_err(|e| ImapProviderError::protocol_detail(e.to_string()))?;
            match response.parsed() {
                async_imap::imap_proto::Response::Done {
                    tag,
                    status,
                    information,
                    ..
                } if tag == &id => {
                    if !matches!(status, async_imap::imap_proto::Status::Ok) {
                        return Err(ImapProviderError::protocol_detail(format!(
                            "UID SEARCH failed: {status:?} {}",
                            information.as_deref().unwrap_or_default()
                        )));
                    }
                    uids.sort_unstable();
                    uids.dedup();
                    return Ok(uids);
                }
                async_imap::imap_proto::Response::MailboxData(
                    async_imap::imap_proto::MailboxDatum::Search(found),
                ) => uids.extend_from_slice(found),
                _ => {}
            }
        }

        Err(ImapProviderError::protocol_detail(
            "UID SEARCH ended before tagged OK".to_string(),
        ))
    }
}

fn is_noselect_attribute(attr: &async_imap::types::NameAttribute<'_>) -> bool {
    matches!(attr, async_imap::types::NameAttribute::NoSelect)
}

fn special_use_from_attributes(
    attributes: &[async_imap::types::NameAttribute<'_>],
) -> Option<String> {
    attributes.iter().find_map(|attr| match attr {
        async_imap::types::NameAttribute::Sent => Some("\\Sent".to_string()),
        async_imap::types::NameAttribute::Drafts => Some("\\Drafts".to_string()),
        async_imap::types::NameAttribute::Trash => Some("\\Trash".to_string()),
        async_imap::types::NameAttribute::Junk => Some("\\Junk".to_string()),
        async_imap::types::NameAttribute::All => Some("\\All".to_string()),
        async_imap::types::NameAttribute::Archive => Some("\\Archive".to_string()),
        async_imap::types::NameAttribute::Flagged => Some("\\Flagged".to_string()),
        _ => None,
    })
}

/// Per-folder counts captured from an IMAP `STATUS` response, decoupled
/// from `async_imap::types::Mailbox` so `folder_info_from_status` stays
/// unit-testable without a live server.
struct MailboxStatus {
    exists: u32,
    unseen: Option<u32>,
    uid_validity: Option<u32>,
    uid_next: Option<u32>,
    highest_modseq: Option<u64>,
}

/// Build a `FolderInfo` from a folder's `STATUS` result. A `STATUS` error
/// for one mailbox (shared namespace, missing perms, deleted between LIST
/// and STATUS) must not abort discovery of every other folder, so on error
/// we `warn!` and emit the folder with unknown counts rather than aborting.
fn folder_info_from_status(
    name: String,
    special_use: Option<String>,
    delimiter: Option<String>,
    status: Result<MailboxStatus>,
) -> FolderInfo {
    match status {
        Ok(status) => FolderInfo {
            name,
            special_use,
            delimiter,
            unread_count: status.unseen,
            total_count: Some(status.exists),
            uid_validity: status.uid_validity,
            uid_next: status.uid_next,
            highest_modseq: status.highest_modseq,
            namespace_prefix: None,
        },
        Err(error) => {
            tracing::warn!(
                folder = %name,
                %error,
                "IMAP STATUS failed; emitting folder with unknown counts instead of aborting sync"
            );
            FolderInfo {
                name,
                special_use,
                delimiter,
                unread_count: None,
                total_count: None,
                uid_validity: None,
                uid_next: None,
                highest_modseq: None,
                namespace_prefix: None,
            }
        }
    }
}

/// Gmail's system labels, as X-GM-LABELS and SPECIAL-USE name them after the
/// backslash, and as `normalize_gmail_label_provider_id` maps them.
const GMAIL_SYSTEM_LABELS: [&str; 12] = [
    "Inbox",
    "Sent",
    "Draft",
    "Drafts",
    "Important",
    "Starred",
    "Flagged",
    "Trash",
    "Spam",
    "Junk",
    "All",
    "AllMail",
];

/// imap-proto returns a quoted string's content with its escapes still in, in
/// LIST and X-GM-LABELS alike, so a user label keeps them and still matches
/// its folder's name and provider ID. Only Gmail's quoted system labels change:
/// `"\\Inbox"` arrives as `\\Inbox` and becomes `\Inbox`, as its atom form is.
/// A user label such as `\Work` looks the same once quoted, so it is told
/// apart by name and keeps the escaped form its folder has.
fn gmail_label_from_fetch(value: &str, utf8_accept_enabled: bool) -> String {
    match value.strip_prefix("\\\\") {
        Some(name)
            if GMAIL_SYSTEM_LABELS
                .iter()
                .any(|system| system.eq_ignore_ascii_case(name)) =>
        {
            format!("\\{name}")
        }
        _ if utf8_accept_enabled => value.to_string(),
        _ => crate::mutf7::decode_mutf7(value),
    }
}

fn fetched_message_from_attrs(
    attrs: &[async_imap::imap_proto::types::AttributeValue<'_>],
    utf8_accept_enabled: bool,
) -> Option<FetchedMessage> {
    use async_imap::imap_proto::types::{AttributeValue, MessageSection, SectionPath};

    let mut uid = None;
    let mut flags = Vec::new();
    let mut envelope = None;
    let mut body = None;
    let mut header = None;
    let mut size = None;
    let mut internal_date = None;
    let mut gmail_labels = Vec::new();
    let mut gmail_msg_id = None;
    let mut gmail_thread_id = None;

    for attr in attrs {
        match attr {
            AttributeValue::Uid(value) => uid = Some(*value),
            // imap-proto exposes INTERNALDATE as the raw RFC 3501 date string
            // (e.g. "17-Jul-1996 02:44:25 -0700"); parse it into UTC so it can
            AttributeValue::InternalDate(value) => {
                internal_date = crate::parse::parse_imap_date(value.trim()).ok();
            }
            AttributeValue::Flags(values) => {
                flags = values
                    .iter()
                    .map(|flag| flag.as_ref().to_string())
                    .collect();
            }
            AttributeValue::Envelope(value) => envelope = Some(imap_envelope_from_proto(value)),
            AttributeValue::BodySection {
                section: None,
                data: Some(value),
                ..
            }
            | AttributeValue::Rfc822(Some(value)) => body = Some(value.as_ref().to_vec()),
            AttributeValue::BodySection {
                section: Some(SectionPath::Full(MessageSection::Header)),
                data: Some(value),
                ..
            }
            | AttributeValue::Rfc822Header(Some(value)) => header = Some(value.as_ref().to_vec()),
            AttributeValue::Rfc822Size(value) => size = Some(*value),
            AttributeValue::GmailLabels(values) => {
                gmail_labels = values
                    .iter()
                    .map(|label| gmail_label_from_fetch(label.as_ref(), utf8_accept_enabled))
                    .collect();
            }
            AttributeValue::GmailMsgId(value) => gmail_msg_id = Some(*value),
            AttributeValue::GmailThrId(value) => gmail_thread_id = Some(*value),
            _ => {}
        }
    }

    Some(FetchedMessage {
        uid: uid?,
        flags,
        envelope,
        body,
        header,
        size,
        internal_date,
        gmail_labels,
        gmail_msg_id,
        gmail_thread_id,
    })
}

fn imap_envelope_from_proto(env: &async_imap::imap_proto::Envelope<'_>) -> ImapEnvelope {
    let convert_addrs = |addrs: Option<&Vec<async_imap::imap_proto::Address>>| -> Vec<ImapAddress> {
        addrs
            .map(|list| {
                list.iter()
                    .map(|addr| {
                        let mailbox = addr
                            .mailbox
                            .as_ref()
                            .map(|s| String::from_utf8_lossy(s).to_string())
                            .unwrap_or_default();
                        let host = addr
                            .host
                            .as_ref()
                            .map(|s| String::from_utf8_lossy(s).to_string())
                            .unwrap_or_default();
                        let name = addr
                            .name
                            .as_ref()
                            .map(|s| String::from_utf8_lossy(s).to_string());
                        ImapAddress {
                            name,
                            email: format!("{mailbox}@{host}"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    ImapEnvelope {
        date: env
            .date
            .as_ref()
            .map(|d| String::from_utf8_lossy(d).to_string()),
        subject: env
            .subject
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).to_string()),
        from: convert_addrs(env.from.as_ref()),
        to: convert_addrs(env.to.as_ref()),
        cc: convert_addrs(env.cc.as_ref()),
        bcc: convert_addrs(env.bcc.as_ref()),
        message_id: env
            .message_id
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).to_string()),
        in_reply_to: env
            .in_reply_to
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).to_string()),
    }
}

#[async_trait]
impl ImapSession for RealImapSession {
    async fn capabilities(&mut self) -> Result<ImapCapabilities> {
        let capabilities = bounded("CAPABILITY", COMMAND_TIMEOUT, async {
            self.session
                .capabilities()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        Ok(ImapCapabilities {
            move_ext: capabilities.has_str("MOVE"),
            uidplus: capabilities.has_str("UIDPLUS"),
            idle: capabilities.has_str("IDLE"),
            condstore: capabilities.has_str("CONDSTORE"),
            qresync: capabilities.has_str("QRESYNC"),
            namespace: capabilities.has_str("NAMESPACE"),
            list_status: capabilities.has_str("LIST-STATUS"),
            utf8_accept: capabilities.has_str("UTF8=ACCEPT"),
            imap4rev2: capabilities.has_str("IMAP4rev2"),
            x_gm_ext_1: capabilities.has_str("X-GM-EXT-1"),
        })
    }

    async fn select(&mut self, mailbox: &str) -> Result<MailboxInfo> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        let mb = match bounded_imap(
            "SELECT",
            COMMAND_TIMEOUT,
            self.session.select(&wire_mailbox),
        )
        .await?
        {
            Ok(mb) => mb,
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("SELECT", COMMAND_TIMEOUT, async {
                    self.session
                        .select(legacy)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await?
            }
            Err(e) => return Err(ImapProviderError::protocol_detail(e.to_string())),
        };

        Ok(MailboxInfo {
            uid_validity: mb.uid_validity.unwrap_or(0),
            uid_next: mb.uid_next.unwrap_or(0),
            exists: mb.exists,
            highest_modseq: mb.highest_modseq,
        })
    }

    async fn enable(&mut self, capabilities: &[&str]) -> Result<()> {
        if capabilities.is_empty() {
            return Ok(());
        }

        let enabled = bounded("ENABLE", COMMAND_TIMEOUT, async {
            self.session
                .enable(capabilities)
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        if enabled.has_str("UTF8=ACCEPT") {
            self.utf8_accept_enabled = true;
        }
        Ok(())
    }

    async fn namespace(&mut self) -> Result<Option<NamespaceInfo>> {
        let namespace = bounded("NAMESPACE", COMMAND_TIMEOUT, async {
            self.session
                .namespace()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        Ok(Some(NamespaceInfo {
            personal_prefix: namespace
                .personal
                .first()
                .map(|entry| self.decode_mailbox(&entry.prefix)),
            delimiter: namespace
                .personal
                .first()
                .and_then(|entry| entry.delimiter.clone()),
        }))
    }

    async fn select_qresync(
        &mut self,
        mailbox: &str,
        uid_validity: u32,
        highest_modseq: u64,
        known_uids: &str,
    ) -> Result<QresyncInfo> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        let qresync_param = format!("{uid_validity} {highest_modseq} {known_uids}");
        let response = match bounded_imap(
            "SELECT (QRESYNC)",
            SLOW_COMMAND_TIMEOUT,
            self.session
                .select_qresync(&wire_mailbox, qresync_param.clone()),
        )
        .await?
        {
            Ok(response) => response,
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("SELECT (QRESYNC)", SLOW_COMMAND_TIMEOUT, async {
                    self.session
                        .select_qresync(legacy, qresync_param)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await?
            }
            Err(e) => return Err(ImapProviderError::protocol_detail(e.to_string())),
        };

        Ok(QresyncInfo {
            mailbox: MailboxInfo {
                uid_validity: response.mailbox.uid_validity.unwrap_or(0),
                uid_next: response.mailbox.uid_next.unwrap_or(0),
                exists: response.mailbox.exists,
                highest_modseq: response.mailbox.highest_modseq,
            },
            vanished: response
                .vanished
                .into_iter()
                .flat_map(std::iter::Iterator::collect::<Vec<_>>)
                .collect(),
            changed: response
                .fetches
                .into_iter()
                .filter_map(|fetch| fetch.uid)
                .collect(),
        })
    }

    async fn uid_fetch(&mut self, uid_set: &str, query: &str) -> Result<Vec<FetchedMessage>> {
        let id = bounded("UID FETCH dispatch", COMMAND_TIMEOUT, async {
            self.session
                .run_command(format!("UID FETCH {uid_set} {query}"))
                .await
                .map_err(|e| ImapProviderError::fetch_detail(e.to_string()))
        })
        .await?;

        let mut messages = Vec::new();
        let mut saw_done = false;
        while let Some(response) =
            tokio::time::timeout(COMMAND_TIMEOUT, self.session.read_response())
                .await
                .map_err(|_| command_timeout_error("UID FETCH read", COMMAND_TIMEOUT))?
        {
            let response = response.map_err(|e| ImapProviderError::fetch_detail(e.to_string()))?;
            match response.parsed() {
                async_imap::imap_proto::Response::Done {
                    tag,
                    status,
                    information,
                    ..
                } if tag == &id => {
                    if matches!(status, async_imap::imap_proto::Status::Ok) {
                        saw_done = true;
                        break;
                    }
                    return Err(ImapProviderError::fetch_detail(format!(
                        "UID FETCH failed: {status:?} {}",
                        information.as_deref().unwrap_or_default()
                    )));
                }
                async_imap::imap_proto::Response::Fetch(_, attrs) => {
                    if let Some(message) =
                        fetched_message_from_attrs(attrs, self.utf8_accept_enabled)
                    {
                        messages.push(message);
                    }
                }
                _ => {}
            }
        }

        if !saw_done {
            return Err(ImapProviderError::fetch_detail(
                "UID FETCH ended before tagged OK".to_string(),
            ));
        }

        Ok(messages)
    }

    async fn uid_search(&mut self, query: &str) -> Result<Vec<u32>> {
        self.uid_search_within(query, COMMAND_TIMEOUT).await
    }

    async fn uid_store(&mut self, uid_set: &str, flags: &str) -> Result<()> {
        self.run_to_ok("UID STORE", &format!("UID STORE {uid_set} {flags}"))
            .await
    }

    async fn uid_store_gmail_labels(
        &mut self,
        uid_set: &str,
        op: GmailLabelStoreOp,
        labels: &[GmailLabelToken],
    ) -> Result<()> {
        if labels.is_empty() {
            return Ok(());
        }
        for token in labels {
            validate_gmail_label_token(token)?;
        }
        let encoded_labels: Vec<GmailLabelToken> = labels
            .iter()
            .map(|token| match token {
                GmailLabelToken::System(system) => GmailLabelToken::System(*system),
                GmailLabelToken::User(name) => GmailLabelToken::User(self.encode_mailbox(name)),
            })
            .collect();
        let command = format_uid_store_gmail_labels_command(uid_set, op, &encoded_labels)?;
        self.run_to_ok("UID STORE X-GM-LABELS", &command).await
    }

    async fn uid_copy(&mut self, uid_set: &str, mailbox: &str) -> Result<()> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        match bounded_imap(
            "UID COPY",
            COMMAND_TIMEOUT,
            self.session.uid_copy(uid_set, &wire_mailbox),
        )
        .await?
        {
            Ok(()) => Ok(()),
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("UID COPY", COMMAND_TIMEOUT, async {
                    self.session
                        .uid_copy(uid_set, legacy)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await
            }
            Err(e) => Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }

    async fn uid_move(&mut self, uid_set: &str, mailbox: &str) -> Result<()> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        match bounded_imap(
            "UID MOVE",
            COMMAND_TIMEOUT,
            self.session.uid_mv(uid_set, &wire_mailbox),
        )
        .await?
        {
            Ok(()) => Ok(()),
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("UID MOVE", COMMAND_TIMEOUT, async {
                    self.session
                        .uid_mv(uid_set, legacy)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await
            }
            Err(e) => Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }

    async fn uid_append(
        &mut self,
        mailbox: &str,
        flags: &[&str],
        body: &[u8],
    ) -> Result<Option<u32>> {
        // The vendored `mxr-async-imap` `append` returns `Result<()>`: it
        // consumes the tagged OK line without surfacing the APPENDUID, so the
        // new UID is not available here even on a UIDPLUS server. File the
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        let flags = (!flags.is_empty()).then(|| format!("({})", flags.join(" ")));
        let timeout = append_timeout(body.len());
        match bounded_imap(
            "APPEND",
            timeout,
            self.session
                .append(&wire_mailbox, flags.as_deref(), None, body),
        )
        .await?
        {
            Ok(()) => Ok(None),
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("APPEND", timeout, async {
                    self.session
                        .append(legacy, flags.as_deref(), None, body)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await?;
                Ok(None)
            }
            Err(e) => Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }

    async fn uid_expunge(&mut self, uid_set: &str) -> Result<()> {
        self.run_to_ok("UID EXPUNGE", &format!("UID EXPUNGE {uid_set}"))
            .await
    }

    async fn expunge(&mut self) -> Result<()> {
        self.run_to_ok("EXPUNGE", "EXPUNGE").await
    }

    async fn list_folders(&mut self) -> Result<Vec<FolderInfo>> {
        // Discover folders with a plain LIST so per-folder attributes (notably
        // \Noselect) are populated and the skip below can exclude non-selectable
        // container mailboxes. LIST-STATUS is intentionally avoided: on Gmail it
        // issues STATUS against the non-selectable "[Gmail]" container, and the
        // parsed result drops the \Noselect attribute, letting "[Gmail]" slip
        // through and abort the whole sync on SELECT.
        let names = {
            let stream = bounded("LIST dispatch", COMMAND_TIMEOUT, async {
                self.session
                    .list(Some(""), Some("*"))
                    .await
                    .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
            })
            .await?;

            collect_bounded("LIST", COMMAND_TIMEOUT, stream).await?
        };

        let mut folders = Vec::with_capacity(names.len());
        for name in &names {
            // Skip non-selectable container folders (e.g. Gmail's "[Gmail]" parent,
            // marked \Noselect). Issuing SELECT against them aborts the whole sync.
            if name.attributes().iter().any(is_noselect_attribute) {
                continue;
            }

            let status = tokio::time::timeout(
                SLOW_COMMAND_TIMEOUT,
                self.session
                    .status(name.name(), "(MESSAGES UNSEEN UIDNEXT UIDVALIDITY)"),
            )
            .await
            .map_err(|_| command_timeout_error("STATUS", SLOW_COMMAND_TIMEOUT))?
            .map(|mailbox| MailboxStatus {
                exists: mailbox.exists,
                unseen: mailbox.unseen,
                uid_validity: mailbox.uid_validity,
                uid_next: mailbox.uid_next,
                highest_modseq: mailbox.highest_modseq,
            })
            .map_err(|e| {
                ImapProviderError::protocol_detail(format!("STATUS {} failed: {e}", name.name()))
            });

            let decoded_name = self.decode_mailbox(name.name());
            let special_use = special_use_from_attributes(name.attributes());

            let special_use = if decoded_name.eq_ignore_ascii_case("inbox") && special_use.is_none()
            {
                Some("\\Inbox".to_string())
            } else {
                special_use
            };

            // Namespace discovery is optional, and some servers answer it in a
            // format the upstream parser rejects. Avoid issuing NAMESPACE here
            // so folder discovery remains usable for account setup and sync.
            folders.push(folder_info_from_status(
                decoded_name,
                special_use,
                name.delimiter().map(ToString::to_string),
                status,
            ));
        }

        Ok(folders)
    }

    async fn create_mailbox(&mut self, mailbox: &str) -> Result<()> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        bounded("CREATE", COMMAND_TIMEOUT, async {
            self.session
                .create(&wire_mailbox)
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        Ok(())
    }

    async fn rename_mailbox(&mut self, old_mailbox: &str, new_mailbox: &str) -> Result<()> {
        let wire_old = self.encode_mailbox(old_mailbox);
        let wire_new = self.encode_mailbox(new_mailbox);
        let legacy_old = self
            .legacy_wire_mailbox(old_mailbox)
            .filter(|&legacy| legacy != wire_old);
        match bounded_imap(
            "RENAME",
            COMMAND_TIMEOUT,
            self.session.rename(&wire_old, &wire_new),
        )
        .await?
        {
            Ok(()) => Ok(()),
            Err(async_imap::error::Error::No(_)) if legacy_old.is_some() => {
                let legacy = legacy_old.unwrap_or(old_mailbox);
                bounded("RENAME", COMMAND_TIMEOUT, async {
                    self.session
                        .rename(legacy, &wire_new)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await
            }
            Err(e) => Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }

    async fn delete_mailbox(&mut self, mailbox: &str) -> Result<()> {
        let wire_mailbox = self.encode_mailbox(mailbox);
        let legacy_fallback = self
            .legacy_wire_mailbox(mailbox)
            .filter(|&legacy| legacy != wire_mailbox);
        match bounded_imap(
            "DELETE",
            COMMAND_TIMEOUT,
            self.session.delete(&wire_mailbox),
        )
        .await?
        {
            Ok(()) => Ok(()),
            Err(async_imap::error::Error::No(_)) if legacy_fallback.is_some() => {
                let legacy = legacy_fallback.unwrap_or(mailbox);
                bounded("DELETE", COMMAND_TIMEOUT, async {
                    self.session
                        .delete(legacy)
                        .await
                        .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
                })
                .await
            }
            Err(e) => Err(ImapProviderError::protocol_detail(e.to_string())),
        }
    }

    async fn logout(&mut self) -> Result<()> {
        bounded("LOGOUT", COMMAND_TIMEOUT, async {
            self.session
                .logout()
                .await
                .map_err(|e| ImapProviderError::protocol_detail(e.to_string()))
        })
        .await?;
        Ok(())
    }
}

#[cfg(test)]
pub mod mock {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, Default)]
    pub struct CommandLog {
        pub commands: Vec<String>,
    }

    pub(crate) struct MockSessionState {
        select_responses: VecDeque<MailboxInfo>,
        pub(crate) fetch_queues_by_mailbox: HashMap<String, VecDeque<Result<Vec<FetchedMessage>>>>,
        /// Per-mailbox UID set returned by `UID SEARCH ALL`. None means an empty
        /// set; tests opt in by inserting via `MockImapSessionFactory`.
        pub(crate) uid_search_results: HashMap<String, Vec<u32>>,
        /// UID returned by `uid_append` (simulating a UIDPLUS server's
        /// APPENDUID). `None` mimics a server that does not report the UID.
        pub(crate) append_uid: Option<u32>,
        pub(crate) create_mailbox_error: Option<String>,
        pub(crate) uid_search_fails: bool,
    }

    pub struct MockImapSession {
        pub mailbox_info: MailboxInfo,
        pub capabilities: ImapCapabilities,
        pub namespace: Option<NamespaceInfo>,
        pub qresync_response: Option<QresyncInfo>,
        pub qresync_times_out: bool,
        pub folders: Vec<FolderInfo>,
        pub log: Arc<Mutex<CommandLog>>,
        state: Arc<Mutex<MockSessionState>>,
        selected_mailbox: Option<String>,
    }

    impl MockImapSession {
        pub(crate) fn new(
            mailbox_info: MailboxInfo,
            capabilities: ImapCapabilities,
            namespace: Option<NamespaceInfo>,
            qresync_response: Option<QresyncInfo>,
            folders: Vec<FolderInfo>,
            log: Arc<Mutex<CommandLog>>,
            state: Arc<Mutex<MockSessionState>>,
        ) -> Self {
            Self {
                mailbox_info,
                capabilities,
                namespace,
                qresync_response,
                qresync_times_out: false,
                folders,
                log,
                state,
                selected_mailbox: None,
            }
        }
    }

    #[async_trait]
    impl ImapSession for MockImapSession {
        async fn capabilities(&mut self) -> Result<ImapCapabilities> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push("CAPABILITY".to_string());
            Ok(self.capabilities.clone())
        }

        async fn enable(&mut self, capabilities: &[&str]) -> Result<()> {
            if !capabilities.is_empty() {
                self.log
                    .lock()
                    .unwrap()
                    .commands
                    .push(format!("ENABLE {}", capabilities.join(" ")));
            }
            Ok(())
        }

        async fn namespace(&mut self) -> Result<Option<NamespaceInfo>> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push("NAMESPACE".to_string());
            Ok(self.namespace.clone())
        }

        async fn select(&mut self, mailbox: &str) -> Result<MailboxInfo> {
            self.selected_mailbox = Some(mailbox.to_string());
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("SELECT {mailbox}"));
            Ok(self
                .state
                .lock()
                .unwrap()
                .select_responses
                .pop_front()
                .unwrap_or_else(|| self.mailbox_info.clone()))
        }

        async fn select_qresync(
            &mut self,
            mailbox: &str,
            _uid_validity: u32,
            _highest_modseq: u64,
            _known_uids: &str,
        ) -> Result<QresyncInfo> {
            self.selected_mailbox = Some(mailbox.to_string());
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("SELECT {mailbox} QRESYNC"));
            if self.qresync_times_out {
                return Err(command_timeout_error(
                    "SELECT (QRESYNC)",
                    SLOW_COMMAND_TIMEOUT,
                ));
            }
            Ok(self
                .qresync_response
                .clone()
                .unwrap_or_else(|| QresyncInfo {
                    mailbox: self.mailbox_info.clone(),
                    vanished: vec![],
                    changed: vec![],
                }))
        }

        async fn uid_fetch(&mut self, uid_set: &str, query: &str) -> Result<Vec<FetchedMessage>> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID FETCH {uid_set} {query}"));
            if query == "(UID FLAGS)" {
                return Ok(Vec::new());
            }
            let mailbox = self
                .selected_mailbox
                .clone()
                .unwrap_or_else(|| "INBOX".to_string());
            let mut state = self.state.lock().unwrap();
            state
                .fetch_queues_by_mailbox
                .get_mut(&mailbox)
                .and_then(VecDeque::pop_front)
                .unwrap_or_else(|| {
                    if query != crate::copy_once::COPY_IDENTITY {
                        return Ok(Vec::new());
                    }
                    Ok(vec![FetchedMessage {
                        uid: uid_set.parse().unwrap(),
                        flags: Vec::new(),
                        envelope: None,
                        body: None,
                        header: Some(b"Subject: here\r\n\r\n".to_vec()),
                        size: Some(70),
                        internal_date: None,
                        gmail_labels: Vec::new(),
                        gmail_msg_id: None,
                        gmail_thread_id: None,
                    }])
                })
        }

        async fn uid_search(&mut self, query: &str) -> Result<Vec<u32>> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID SEARCH {query}"));
            let mailbox = self
                .selected_mailbox
                .clone()
                .unwrap_or_else(|| "INBOX".to_string());
            if self.state.lock().unwrap().uid_search_fails {
                return Err(ImapProviderError::Protocol("UID SEARCH failed".into()));
            }
            Ok(self
                .state
                .lock()
                .unwrap()
                .uid_search_results
                .get(&mailbox)
                .cloned()
                .unwrap_or_default())
        }

        async fn uid_store(&mut self, uid_set: &str, flags: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID STORE {uid_set} {flags}"));
            Ok(())
        }

        async fn uid_store_gmail_labels(
            &mut self,
            uid_set: &str,
            op: GmailLabelStoreOp,
            labels: &[GmailLabelToken],
        ) -> Result<()> {
            if labels.is_empty() {
                return Ok(());
            }
            let command = format_uid_store_gmail_labels_command(uid_set, op, labels)?;
            self.log.lock().unwrap().commands.push(command);
            Ok(())
        }

        async fn uid_copy(&mut self, uid_set: &str, mailbox: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID COPY {uid_set} {mailbox}"));
            Ok(())
        }

        async fn uid_move(&mut self, uid_set: &str, mailbox: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID MOVE {uid_set} {mailbox}"));
            Ok(())
        }

        async fn uid_append(
            &mut self,
            mailbox: &str,
            flags: &[&str],
            body: &[u8],
        ) -> Result<Option<u32>> {
            self.log.lock().unwrap().commands.push(format!(
                "APPEND {mailbox} ({}) {{{}}}",
                flags.join(" "),
                body.len()
            ));
            Ok(self.state.lock().unwrap().append_uid)
        }

        async fn uid_expunge(&mut self, uid_set: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("UID EXPUNGE {uid_set}"));
            Ok(())
        }

        async fn expunge(&mut self) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push("EXPUNGE".to_string());
            Ok(())
        }

        async fn list_folders(&mut self) -> Result<Vec<FolderInfo>> {
            self.log.lock().unwrap().commands.push("LIST".to_string());
            Ok(self.folders.clone())
        }

        async fn create_mailbox(&mut self, mailbox: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("CREATE {mailbox}"));
            let create_error = self.state.lock().unwrap().create_mailbox_error.clone();
            if let Some(error) = create_error {
                return Err(ImapProviderError::protocol_detail(error));
            }
            Ok(())
        }

        async fn rename_mailbox(&mut self, old_mailbox: &str, new_mailbox: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("RENAME {old_mailbox} {new_mailbox}"));
            Ok(())
        }

        async fn delete_mailbox(&mut self, mailbox: &str) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .commands
                .push(format!("DELETE {mailbox}"));
            Ok(())
        }

        async fn logout(&mut self) -> Result<()> {
            self.log.lock().unwrap().commands.push("LOGOUT".to_string());
            Ok(())
        }
    }

    pub struct MockImapSessionFactory {
        pub mailbox_info: MailboxInfo,
        pub capabilities: ImapCapabilities,
        pub namespace: Option<NamespaceInfo>,
        pub qresync_response: Option<QresyncInfo>,
        pub qresync_times_out: bool,
        pub folders: Vec<FolderInfo>,
        pub log: Arc<Mutex<CommandLog>>,
        state: Arc<Mutex<MockSessionState>>,
        /// Phase 3.1: when set, `create_idle_watcher` returns a mock
        /// watcher whose `next_event` awaits this Notify. Tests use
        /// `notify_one()` to simulate server-pushed EXISTS/EXPUNGE.
        idle_trigger: Option<std::sync::Arc<tokio::sync::Notify>>,
    }

    impl MockImapSessionFactory {
        pub fn new(
            mailbox_info: MailboxInfo,
            fetch_responses: Vec<Vec<FetchedMessage>>,
            folders: Vec<FolderInfo>,
        ) -> Self {
            let fetch_queues_by_mailbox = build_fetch_queues(&fetch_responses, &folders);
            let uid_search_results = uid_search_results(&fetch_queues_by_mailbox);
            Self {
                mailbox_info,
                capabilities: ImapCapabilities::default(),
                namespace: None,
                qresync_response: None,
                qresync_times_out: false,
                folders,
                log: Arc::new(Mutex::new(CommandLog::default())),
                state: Arc::new(Mutex::new(MockSessionState {
                    select_responses: VecDeque::new(),
                    fetch_queues_by_mailbox,
                    uid_search_results,
                    append_uid: None,
                    create_mailbox_error: None,
                    uid_search_fails: false,
                })),
                idle_trigger: None,
            }
        }

        pub fn enable_idle(&mut self) -> std::sync::Arc<tokio::sync::Notify> {
            let trigger = std::sync::Arc::new(tokio::sync::Notify::new());
            self.idle_trigger = Some(trigger.clone());
            trigger
        }

        pub fn with_capabilities(mut self, capabilities: ImapCapabilities) -> Self {
            self.capabilities = capabilities;
            self
        }

        pub fn with_namespace(mut self, namespace: NamespaceInfo) -> Self {
            self.namespace = Some(namespace);
            self
        }

        pub fn with_qresync(mut self, response: QresyncInfo) -> Self {
            self.qresync_response = Some(response);
            self
        }

        pub fn with_qresync_timeout(mut self) -> Self {
            self.qresync_times_out = true;
            self
        }

        pub fn with_select_responses(self, responses: Vec<MailboxInfo>) -> Self {
            self.state.lock().unwrap().select_responses = responses.into();
            self
        }

        pub fn with_uid_search(self, mailbox: &str, uids: Vec<u32>) -> Self {
            self.state
                .lock()
                .unwrap()
                .uid_search_results
                .insert(mailbox.to_string(), uids);
            self
        }

        pub fn with_failing_uid_search(self) -> Self {
            self.state.lock().unwrap().uid_search_fails = true;
            self
        }

        pub fn with_append_uid(self, uid: u32) -> Self {
            self.state.lock().unwrap().append_uid = Some(uid);
            self
        }

        pub fn with_create_mailbox_error(self, message: impl Into<String>) -> Self {
            self.state.lock().unwrap().create_mailbox_error = Some(message.into());
            self
        }

        pub fn with_mailbox_fetches(
            self,
            mailbox: &str,
            responses: Vec<Vec<FetchedMessage>>,
        ) -> Self {
            let uids = responses
                .iter()
                .flatten()
                .map(|message| message.uid)
                .collect();
            let mut state = self.state.lock().unwrap();
            state
                .fetch_queues_by_mailbox
                .insert(mailbox.to_string(), responses.into_iter().map(Ok).collect());
            state.uid_search_results.insert(mailbox.to_string(), uids);
            drop(state);
            self
        }

        pub fn with_mailbox_fetch_results(
            self,
            mailbox: &str,
            uids: Vec<u32>,
            responses: Vec<Result<Vec<FetchedMessage>>>,
        ) -> Self {
            let mut state = self.state.lock().unwrap();
            state
                .fetch_queues_by_mailbox
                .insert(mailbox.to_string(), responses.into());
            state.uid_search_results.insert(mailbox.to_string(), uids);
            drop(state);
            self
        }

        pub fn commands(&self) -> Vec<String> {
            self.log.lock().unwrap().commands.clone()
        }
    }

    #[async_trait]
    impl ImapSessionFactory for MockImapSessionFactory {
        async fn create_session(&self) -> Result<Box<dyn ImapSession>> {
            let mut session = MockImapSession::new(
                self.mailbox_info.clone(),
                self.capabilities.clone(),
                self.namespace.clone(),
                self.qresync_response.clone(),
                self.folders.clone(),
                self.log.clone(),
                self.state.clone(),
            );
            session.qresync_times_out = self.qresync_times_out;
            Ok(Box::new(session))
        }

        async fn create_idle_watcher(&self) -> Result<Option<Box<dyn mxr_core::IdleWatcher>>> {
            let Some(trigger) = self.idle_trigger.clone() else {
                return Ok(None);
            };
            self.log
                .lock()
                .unwrap()
                .commands
                .push("IDLE_WATCH SELECT INBOX".to_string());
            Ok(Some(Box::new(MockIdleWatcher { trigger })))
        }
    }

    struct MockIdleWatcher {
        trigger: std::sync::Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl mxr_core::IdleWatcher for MockIdleWatcher {
        async fn next_event(&mut self) -> std::result::Result<(), mxr_core::MxrError> {
            self.trigger.notified().await;
            Ok(())
        }
    }

    pub(crate) fn build_fetch_queues(
        fetch_responses: &[Vec<FetchedMessage>],
        folders: &[FolderInfo],
    ) -> HashMap<String, VecDeque<Result<Vec<FetchedMessage>>>> {
        let sync_mailboxes = folders
            .iter()
            .filter(|folder| folder.special_use.as_deref() != Some("\\All"))
            .map(|folder| folder.name.clone())
            .collect::<Vec<_>>();

        let mailbox_names = if sync_mailboxes.is_empty() {
            vec!["INBOX".to_string()]
        } else {
            sync_mailboxes
        };

        let mut queues = HashMap::new();
        if mailbox_names.len() == 1 {
            queues.insert(
                mailbox_names[0].clone(),
                fetch_responses.iter().cloned().map(Ok).collect(),
            );
            return queues;
        }

        if fetch_responses.len() == mailbox_names.len() {
            for (mailbox, response) in mailbox_names
                .into_iter()
                .zip(fetch_responses.iter().cloned())
            {
                queues.insert(mailbox, VecDeque::from(vec![Ok(response)]));
            }
            return queues;
        }

        let mut fallback = VecDeque::new();
        for response in fetch_responses.iter().cloned() {
            fallback.push_back(Ok(response));
        }
        queues.insert("INBOX".to_string(), fallback);
        queues
    }

    fn uid_search_results(
        queues: &HashMap<String, VecDeque<Result<Vec<FetchedMessage>>>>,
    ) -> HashMap<String, Vec<u32>> {
        queues
            .iter()
            .map(|(mailbox, responses)| {
                let mut uids = responses
                    .iter()
                    .filter_map(|response| response.as_ref().ok())
                    .flatten()
                    .map(|message| message.uid)
                    .collect::<Vec<_>>();
                uids.sort_unstable();
                uids.dedup();
                (mailbox.clone(), uids)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;

    #[tokio::test]
    async fn short_fetch_literal_is_classified_as_a_malformed_response() {
        let response = b"* 1 FETCH (BODY[] {4}\r\nabcdef FLAGS (\\Seen) UID 1)\r\nA0001 OK FETCH completed\r\n";
        let transport = std::io::Cursor::new(response.to_vec());
        let mut client = async_imap::Client::new(transport);
        let error = client
            .read_response()
            .await
            .expect("the response should produce one parser result")
            .expect_err("the literal is two bytes longer than announced");
        let error = ImapProviderError::fetch_detail(error.to_string());

        assert!(error.is_malformed_fetch_response());
    }

    async fn parse_one_response(response: &[u8]) -> async_imap::types::ResponseData {
        let transport = std::io::Cursor::new(response.to_vec());
        let mut client = async_imap::Client::new(transport);
        client
            .read_response()
            .await
            .expect("the response should produce one parser result")
            .unwrap()
    }

    async fn fetched_gmail_labels(response: &[u8]) -> Option<Vec<String>> {
        let response = parse_one_response(response).await;
        match response.parsed() {
            async_imap::imap_proto::Response::Fetch(_, attrs) => {
                fetched_message_from_attrs(attrs, false).map(|message| message.gmail_labels)
            }
            _ => None,
        }
    }

    async fn listed_folder_name(response: &[u8]) -> Option<String> {
        let response = parse_one_response(response).await;
        match response.parsed() {
            async_imap::imap_proto::Response::MailboxData(
                async_imap::imap_proto::MailboxDatum::List { name, .. },
            ) => Some(name.to_string()),
            _ => None,
        }
    }

    /// Regression: Gmail sends system labels as quoted strings
    /// (`X-GM-LABELS ("\\Inbox" "\\Sent")`), and imap-proto returns a quoted
    /// string with its escapes still in. They must reach label mapping as
    /// `\Inbox` and `\Sent`, as atoms do, or `INBOX` and `SENT` never match.
    #[tokio::test]
    async fn quoted_gmail_system_labels_arrive_without_their_escapes() {
        let labels = fetched_gmail_labels(
            b"* 1 FETCH (UID 7 X-GM-LABELS (\"\\\\Inbox\" \"\\\\Sent\" \"\\\\Important\" \"Muy Importante\" Work \\Starred))\r\n",
        )
        .await;

        assert_eq!(
            labels,
            Some(vec![
                "\\Inbox".to_string(),
                "\\Sent".to_string(),
                "\\Important".to_string(),
                "Muy Importante".to_string(),
                "Work".to_string(),
                "\\Starred".to_string(),
            ])
        );
    }

    /// A user label whose name holds `"` or `\` must give the same provider ID
    /// from X-GM-LABELS as its folder does from LIST, or its mail loses the
    /// label. Both keep imap-proto's escaped form, so folder provider IDs, and
    /// the message provider IDs built from them, stay as they were. That holds
    /// for a user label that starts with a backslash, such as `\Work`, too:
    /// quoted, it looks like a system label, but only Gmail's own lose the
    /// escape.
    #[tokio::test]
    async fn user_labels_with_escapes_match_their_folders() {
        let account = mxr_core::id::AccountId::from_provider_id("imap", "labels@example.com");
        let mut folder_ids = Vec::new();
        for list in [
            &b"* LIST (\\HasNoChildren) \"/\" \"Foo\\\"Bar\"\r\n"[..],
            &b"* LIST (\\HasNoChildren) \"/\" \"a\\\\b\"\r\n"[..],
            &b"* LIST (\\HasNoChildren) \"/\" \"\\\\Work\"\r\n"[..],
        ] {
            let name = listed_folder_name(list)
                .await
                .expect("the response should be a LIST");
            folder_ids
                .push(crate::folders::map_gmail_folder_to_label(&name, None, &account).provider_id);
        }
        let label_ids: Vec<String> = fetched_gmail_labels(
            b"* 1 FETCH (UID 7 X-GM-LABELS (\"Foo\\\"Bar\" \"a\\\\b\" \"\\\\Work\"))\r\n",
        )
        .await
        .expect("the response should be a FETCH")
        .into_iter()
        .filter_map(|label| crate::folders::normalize_gmail_label_provider_id(&label))
        .collect();

        assert_eq!(
            folder_ids,
            vec![
                "Foo\\\"Bar".to_string(),
                "a\\\\b".to_string(),
                "\\\\Work".to_string()
            ]
        );
        assert_eq!(label_ids, folder_ids);
    }

    #[tokio::test]
    async fn collect_bounded_times_out_stalled_stream() {
        use futures::StreamExt;
        let limit = std::time::Duration::from_millis(10);
        let first = futures::stream::iter(vec![Ok::<u32, ImapProviderError>(1)]);
        let stalled = first.chain(futures::stream::pending());
        let err = collect_bounded("FETCH", limit, stalled)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("timed out"), "unexpected error: {err}");
    }

    /// Answers each command line with a tagged OK, except `UID SEARCH`: that
    /// gets `* OK still searching` every 20 ms, for up to 30 seconds, and never
    /// a tagged reply. Reads whole lines, as the client can send one in more
    /// than one write.
    fn spawn_server_that_never_finishes_a_search() -> u16 {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let Ok((mut tcp, _)) = listener.accept() else {
                return;
            };
            let mut lines = std::io::BufReader::new(tcp.try_clone().unwrap());
            if tcp.write_all(b"* OK ready\r\n").is_err() {
                return;
            }
            let mut line = String::new();
            while matches!(lines.read_line(&mut line), Ok(n) if n > 0) {
                if line.contains("UID SEARCH") {
                    for _ in 0..1_500 {
                        if tcp.write_all(b"* OK still searching\r\n").is_err() {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    return;
                }
                let tag = line.split_whitespace().next().unwrap_or("a").to_string();
                if tcp
                    .write_all(format!("{tag} OK done\r\n").as_bytes())
                    .is_err()
                {
                    return;
                }
                line.clear();
            }
        });
        port
    }

    #[tokio::test]
    async fn uid_search_times_out_while_the_server_only_sends_untagged_lines() {
        let config = ImapConfig::new(
            "127.0.0.1".into(),
            spawn_server_that_never_finishes_a_search(),
            "user".into(),
            "mxr/test".into(),
            true,
            false,
        )
        .with_password("secret".into());
        let mut session = RealImapSession {
            session: RealImapSessionFactory::new(config)
                .open_authenticated_session()
                .await
                .unwrap(),
            utf8_accept_enabled: false,
        };

        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            session.uid_search_within("ALL", std::time::Duration::from_millis(200)),
        )
        .await
        .expect("the untagged lines kept the search going past its limit");

        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("UID SEARCH timed out"),
            "unexpected error: {err}"
        );
    }

    /// Answers every command with a tagged OK, except those that contain
    /// `broken`: they get `answer`, or a closed connection when there is none.
    fn spawn_server_that_fails(broken: &'static str, answer: Option<&'static str>) -> u16 {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let Ok((mut tcp, _)) = listener.accept() else {
                return;
            };
            let mut lines = std::io::BufReader::new(tcp.try_clone().unwrap());
            if tcp.write_all(b"* OK ready\r\n").is_err() {
                return;
            }
            let mut line = String::new();
            while matches!(lines.read_line(&mut line), Ok(n) if n > 0) {
                let tag = line.split_whitespace().next().unwrap_or("a").to_string();
                let status = match (line.contains(broken), answer) {
                    (true, None) => return,
                    (true, Some(answer)) => answer,
                    (false, _) => "OK done",
                };
                if tcp
                    .write_all(format!("{tag} {status}\r\n").as_bytes())
                    .is_err()
                {
                    return;
                }
                line.clear();
            }
        });
        port
    }

    #[tokio::test]
    async fn a_change_the_server_did_not_confirm_is_an_error() {
        for command in ["UID STORE", "X-GM-LABELS", "UID EXPUNGE", " EXPUNGE"] {
            for answer in [
                Some("OK done"),
                Some("NO [CANNOT] not here"),
                Some("BAD what"),
                None,
            ] {
                let config = ImapConfig::new(
                    "127.0.0.1".into(),
                    spawn_server_that_fails(command, answer),
                    "user".into(),
                    "mxr/test".into(),
                    true,
                    false,
                )
                .with_password("secret".into());
                let mut session = RealImapSession {
                    session: RealImapSessionFactory::new(config)
                        .open_authenticated_session()
                        .await
                        .unwrap(),
                    utf8_accept_enabled: false,
                };

                let result = match command {
                    "UID STORE" => session.uid_store("7", "+FLAGS (\\Seen)").await,
                    "X-GM-LABELS" => {
                        let work = GmailLabelToken::User("Work".into());
                        session
                            .uid_store_gmail_labels("7", GmailLabelStoreOp::Add, &[work])
                            .await
                    }
                    "UID EXPUNGE" => session.uid_expunge("7").await,
                    _ => session.expunge().await,
                };

                assert_eq!(
                    result.is_ok(),
                    answer == Some("OK done"),
                    "{command} answered with {answer:?}: {result:?}"
                );
            }
        }
    }

    #[test]
    fn folder_info_from_status_ok_populates_counts() {
        let info = folder_info_from_status(
            "Archive".to_string(),
            Some("\\Archive".to_string()),
            Some("/".to_string()),
            Ok(MailboxStatus {
                exists: 12,
                unseen: Some(3),
                uid_validity: Some(1),
                uid_next: Some(20),
                highest_modseq: Some(99),
            }),
        );
        assert_eq!(info.name, "Archive");
        assert_eq!(info.total_count, Some(12));
        assert_eq!(info.unread_count, Some(3));
        assert_eq!(info.uid_next, Some(20));
    }

    #[test]
    fn uid_store_gmail_labels_formats_system_and_quoted_user_labels() {
        let add = format_uid_store_gmail_labels_command(
            "42",
            GmailLabelStoreOp::Add,
            &[
                GmailLabelToken::System(GmailSystemLabel::Inbox),
                GmailLabelToken::System(GmailSystemLabel::Sent),
                GmailLabelToken::System(GmailSystemLabel::Important),
                GmailLabelToken::User("Work".to_string()),
                GmailLabelToken::User("Muy Importante".to_string()),
            ],
        )
        .unwrap();
        assert_eq!(
            add,
            "UID STORE 42 +X-GM-LABELS.SILENT (\\Inbox \\Sent \\Important \"Work\" \"Muy Importante\")"
        );

        let remove = format_uid_store_gmail_labels_command(
            "42",
            GmailLabelStoreOp::Remove,
            &[
                GmailLabelToken::System(GmailSystemLabel::Inbox),
                GmailLabelToken::System(GmailSystemLabel::Junk),
                GmailLabelToken::User("Foo\"Bar".to_string()),
                GmailLabelToken::User("a\\b".to_string()),
                GmailLabelToken::User("x) (\\Deleted".to_string()),
            ],
        )
        .unwrap();
        assert_eq!(
            remove,
            "UID STORE 42 -X-GM-LABELS.SILENT (\\Inbox \\Junk \"Foo\\\"Bar\" \"a\\\\b\" \"x) (\\\\Deleted\")"
        );
    }

    #[test]
    fn uid_store_gmail_labels_rejects_empty_and_control_character_labels() {
        let empty_err = format_uid_store_gmail_labels_command("42", GmailLabelStoreOp::Add, &[])
            .unwrap_err()
            .to_string();
        assert!(empty_err.contains("at least one label"), "got: {empty_err}");

        for bad in ["", "line\r\ninject", "null\0byte", "tab\tlabel"] {
            let err = format_uid_store_gmail_labels_command(
                "42",
                GmailLabelStoreOp::Add,
                &[GmailLabelToken::User(bad.to_string())],
            )
            .unwrap_err()
            .to_string();
            assert!(
                err.contains("unsafe Gmail IMAP label"),
                "expected rejection for {bad:?}, got: {err}"
            );
        }
    }
}
