#![cfg(test)]
#![allow(dead_code)]

use mxr_core::id::*;
use mxr_core::types::*;

pub(crate) struct TestEnvelopeBuilder {
    id: MessageId,
    account_id: AccountId,
    provider_id: String,
    thread_id: ThreadId,
    message_id_header: Option<String>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    from: Address,
    to: Vec<Address>,
    cc: Vec<Address>,
    bcc: Vec<Address>,
    subject: String,
    date: chrono::DateTime<chrono::Utc>,
    flags: MessageFlags,
    snippet: String,
    has_attachments: bool,
    size_bytes: u64,
    unsubscribe: UnsubscribeMethod,
    link_count: u32,
    body_word_count: u32,
    label_provider_ids: Vec<String>,
}

#[allow(dead_code)]
impl TestEnvelopeBuilder {
    pub(crate) fn new() -> Self {
        Self {
            id: MessageId::new(),
            account_id: AccountId::new(),
            provider_id: "fake-1".to_string(),
            thread_id: ThreadId::new(),
            message_id_header: Some("<test@example.com>".to_string()),
            in_reply_to: None,
            references: vec![],
            from: Address {
                name: Some("Alice".to_string()),
                email: "alice@example.com".to_string(),
            },
            to: vec![Address {
                name: None,
                email: "bob@example.com".to_string(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Test subject".to_string(),
            date: chrono::Utc::now(),
            flags: MessageFlags::empty(),
            snippet: "Preview text".to_string(),
            has_attachments: false,
            size_bytes: 1024,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            label_provider_ids: vec![],
        }
    }

    pub(crate) fn subject(mut self, s: impl Into<String>) -> Self {
        self.subject = s.into();
        self
    }

    pub(crate) fn sender_address(mut self, name: &str, email: &str) -> Self {
        self.from = Address {
            name: Some(name.to_string()),
            email: email.to_string(),
        };
        self
    }

    pub(crate) fn recipient_address(mut self, name: Option<&str>, email: &str) -> Self {
        self.to = vec![Address {
            name: name.map(std::string::ToString::to_string),
            email: email.to_string(),
        }];
        self
    }

    pub(crate) fn to(mut self, to: Vec<Address>) -> Self {
        self.to = to;
        self
    }

    pub(crate) fn flags(mut self, f: MessageFlags) -> Self {
        self.flags = f;
        self
    }

    pub(crate) fn account_id(mut self, id: AccountId) -> Self {
        self.account_id = id;
        self
    }

    pub(crate) fn thread_id(mut self, id: ThreadId) -> Self {
        self.thread_id = id;
        self
    }

    pub(crate) fn provider_id(mut self, id: impl Into<String>) -> Self {
        self.provider_id = id.into();
        self
    }

    pub(crate) fn label_provider_ids(mut self, ids: Vec<String>) -> Self {
        self.label_provider_ids = ids;
        self
    }

    pub(crate) fn date(mut self, d: chrono::DateTime<chrono::Utc>) -> Self {
        self.date = d;
        self
    }

    pub(crate) fn has_attachments(mut self, v: bool) -> Self {
        self.has_attachments = v;
        self
    }

    pub(crate) fn snippet(mut self, s: impl Into<String>) -> Self {
        self.snippet = s.into();
        self
    }

    pub(crate) fn size_bytes(mut self, n: u64) -> Self {
        self.size_bytes = n;
        self
    }

    pub(crate) fn message_id_header(mut self, h: Option<String>) -> Self {
        self.message_id_header = h;
        self
    }

    pub(crate) fn in_reply_to(mut self, r: Option<String>) -> Self {
        self.in_reply_to = r;
        self
    }

    pub(crate) fn references(mut self, r: Vec<String>) -> Self {
        self.references = r;
        self
    }

    pub(crate) fn unsubscribe(mut self, u: UnsubscribeMethod) -> Self {
        self.unsubscribe = u;
        self
    }

    pub(crate) fn build(self) -> Envelope {
        Envelope {
            id: self.id,
            account_id: self.account_id,
            provider_id: self.provider_id,
            thread_id: self.thread_id,
            message_id_header: self.message_id_header,
            in_reply_to: self.in_reply_to,
            references: self.references,
            from: self.from,
            to: self.to,
            cc: self.cc,
            bcc: self.bcc,
            subject: self.subject,
            date: self.date,
            flags: self.flags,
            snippet: self.snippet,
            has_attachments: self.has_attachments,
            size_bytes: self.size_bytes,
            unsubscribe: self.unsubscribe,
            link_count: self.link_count,
            body_word_count: self.body_word_count,
            label_provider_ids: self.label_provider_ids,
            keywords: std::collections::BTreeSet::new(),
        }
    }
}

/// Shorthand: returns a default test envelope (same defaults as TestEnvelopeBuilder::new).
#[allow(dead_code)]
pub(crate) fn test_envelope() -> Envelope {
    TestEnvelopeBuilder::new().build()
}

/// Complete setup for a stand-in that exercises ordinary requests through the
/// shared client. Keep declaration out of command request/order assertions.
pub(crate) async fn accept_client_declaration<S>(
    framed: &mut tokio_util::codec::Framed<S, mxr_protocol::IpcCodec>,
    source: mxr_protocol::ClientKind,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use futures::{SinkExt, StreamExt};
    use mxr_protocol::{ClientKind, IpcMessage, IpcPayload, Request, Response, ResponseData};
    let frame = framed
        .next()
        .await
        .expect("client declaration")
        .expect("decode declaration");
    assert_eq!(frame.source, source);
    assert!(
        matches!(frame.payload, IpcPayload::Request(Request::DeclareClient { kind, protocol_version })
        if kind == source && protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION)
    );
    framed
        .send(IpcMessage {
            expected_workspace: None,
            id: frame.id,
            source: ClientKind::Daemon,
            payload: IpcPayload::Response(Response::Ok {
                data: ResponseData::Ack,
            }),
        })
        .await
        .expect("declaration ack");
}

/// A daemon that answers only what a `--search` bulk command sends: the
/// search, the envelope lookup, the unsubscribe plan and the mutation. It holds
/// `matching` messages newest first and returns the first `limit` of them,
/// with `has_more` set when more remain, the way the real daemon pages a
/// search. Tests drive the production
/// selection and mutation code through a real `IpcClient` against it.
pub(crate) struct FakeBulkDaemon {
    _dir: tempfile::TempDir,
    socket: std::path::PathBuf,
    /// The messages the search matches, newest first.
    pub(crate) message_ids: Vec<MessageId>,
    /// Every request that arrived, in order.
    pub(crate) requests: std::sync::Arc<std::sync::Mutex<Vec<mxr_protocol::Request>>>,
    /// A label per request as it arrives, shared with `NoticeSink` so a test can
    /// see whether a notice was written before a mutation request arrived.
    pub(crate) events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl FakeBulkDaemon {
    pub(crate) fn start(matching: usize) -> Self {
        Self::start_with_total(matching, matching)
    }

    /// Like [`Self::start`], but the search reports `total` as its match count
    /// whatever `matching` is. The real total is an estimate; `has_more` is the
    /// exact signal and always follows `matching`.
    pub(crate) fn start_with_total(matching: usize, total: usize) -> Self {
        use futures::{SinkExt, StreamExt};
        use mxr_protocol::{ClientKind, IpcCodec, IpcMessage, IpcPayload, Request, Response};

        let dir = tempfile::tempdir().expect("temporary socket directory");
        let socket = dir.path().join("d.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind fake daemon");
        let message_ids: Vec<MessageId> = (0..matching).map(|_| MessageId::new()).collect();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let served_ids = message_ids.clone();
        let served_requests = requests.clone();
        let served_events = events.clone();
        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let mut framed = tokio_util::codec::Framed::new(stream, IpcCodec::new());
            accept_client_declaration(&mut framed, ClientKind::Cli).await;
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    continue;
                };
                served_requests
                    .lock()
                    .expect("request log")
                    .push(request.clone());
                let (label, response) = match request {
                    Request::Search { limit, .. } => (
                        "search",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::SearchResults {
                                results: served_ids
                                    .iter()
                                    .take(limit as usize)
                                    .map(|id| mxr_protocol::SearchResultItem {
                                        message_id: id.clone(),
                                        account_id: AccountId::new(),
                                        thread_id: ThreadId::new(),
                                        score: 1.0,
                                        mode: SearchMode::Lexical,
                                    })
                                    .collect(),
                                total: total as u32,
                                has_more: served_ids.len() > limit as usize,
                                next_offset: None,
                                explain: None,
                                limit: Some(limit),
                                degraded: None,
                            },
                        },
                    ),
                    Request::ListEnvelopesByIds { message_ids } => (
                        "envelopes",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::Envelopes {
                                envelopes: message_ids
                                    .into_iter()
                                    .map(|id| {
                                        let mut envelope = TestEnvelopeBuilder::new().build();
                                        envelope.id = id;
                                        envelope
                                    })
                                    .collect(),
                            },
                        },
                    ),
                    Request::PlanUnsubscribe { message_ids } => (
                        "plan",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::UnsubscribePlan {
                                plan: mxr_protocol::UnsubscribePlanData {
                                    matched_messages: message_ids.len() as u32,
                                    request: message_ids.first().map(|id| {
                                        mxr_protocol::UnsubscribePlanRequestData {
                                            message_id: id.clone(),
                                            method: UnsubscribeMethod::HttpLink {
                                                url: "https://example.com/unsubscribe".into(),
                                            },
                                        }
                                    }),
                                    already_unsubscribed: false,
                                },
                            },
                        },
                    ),
                    Request::Unsubscribe { .. } => (
                        "unsubscribe",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::Ack,
                        },
                    ),
                    Request::Mutation { .. } => (
                        "mutation",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::Ack,
                        },
                    ),
                    Request::StartMutationJob { .. } => (
                        "mutation",
                        Response::Ok {
                            data: mxr_protocol::ResponseData::JobStarted {
                                job: serde_json::from_value(serde_json::json!({
                                    "job_id": "job-1",
                                    "kind": "mutation",
                                    "status": "running",
                                    "progress": {
                                        "total": 0, "completed": 0, "succeeded": 0,
                                        "skipped": 0, "failed": 0
                                    },
                                    "started_at": 0
                                }))
                                .expect("job fixture"),
                            },
                        },
                    ),
                    other => unreachable!("the fake bulk daemon was sent {other:?}"),
                };
                served_events
                    .lock()
                    .expect("event log")
                    .push(label.to_owned());
                let reply = IpcMessage {
                    expected_workspace: None,
                    id: message.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(response),
                };
                if framed.send(reply).await.is_err() {
                    return;
                }
            }
        });

        Self {
            _dir: dir,
            socket,
            message_ids,
            requests,
            events,
        }
    }

    pub(crate) async fn client(&self) -> crate::ipc_client::IpcClient {
        crate::ipc_client::IpcClient::connect_to(&self.socket)
            .await
            .expect("connect to fake bulk daemon")
    }

    pub(crate) fn search_requests(&self) -> Vec<mxr_protocol::Request> {
        self.requests
            .lock()
            .expect("request log")
            .iter()
            .filter(|request| matches!(request, mxr_protocol::Request::Search { .. }))
            .cloned()
            .collect()
    }

    pub(crate) fn notice_sink(&self) -> NoticeSink {
        NoticeSink {
            events: self.events.clone(),
            line: Vec::new(),
        }
    }
}

/// Stands in for stderr: each finished line lands in the daemon's event log as
/// `notice: <line>`.
pub(crate) struct NoticeSink {
    events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    line: Vec<u8>,
}

impl std::io::Write for NoticeSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        for byte in buf {
            if *byte == b'\n' {
                let line = String::from_utf8_lossy(&self.line).into_owned();
                self.events
                    .lock()
                    .expect("event log")
                    .push(format!("notice: {line}"));
                self.line.clear();
            } else {
                self.line.push(*byte);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A [`crate::DaemonHost`] for tests whose command must stop before it
/// reaches the daemon library.
pub(crate) struct UnreachableHost;

#[async_trait::async_trait]
impl crate::DaemonHost for UnreachableHost {
    async fn run_daemon(&self, _: bool, _: Option<u16>) -> anyhow::Result<()> {
        unreachable!("this test must not reach the daemon library")
    }

    async fn run_stdio(&self) -> anyhow::Result<()> {
        unreachable!("this test must not reach the daemon library")
    }

    async fn bug_report_markdown(
        &self,
        _: &crate::commands::bug_report::BugReportOptions,
    ) -> anyhow::Result<String> {
        unreachable!("this test must not reach the daemon library")
    }

    async fn sync_history(
        &self,
        _: &mxr_store::Store,
    ) -> anyhow::Result<Vec<mxr_protocol::AccountSyncHistory>> {
        unreachable!("this test must not reach the daemon library")
    }

    fn doctor_data_stats(&self, _: mxr_store::StoreRecordCounts) -> mxr_protocol::DoctorDataStats {
        unreachable!("this test must not reach the daemon library")
    }

    fn doctor_findings(
        &self,
        _: mxr_protocol::DoctorFindingInputs<'_>,
    ) -> Vec<mxr_protocol::DoctorFinding> {
        unreachable!("this test must not reach the daemon library")
    }

    fn no_error_findings(&self, _: &[mxr_protocol::DoctorFinding]) -> bool {
        unreachable!("this test must not reach the daemon library")
    }

    fn latest_successful_sync_at(&self, _: &[mxr_protocol::AccountSyncStatus]) -> Option<String> {
        unreachable!("this test must not reach the daemon library")
    }

    fn recent_log_lines(&self, _: usize, _: Option<&str>) -> std::io::Result<Vec<String>> {
        unreachable!("this test must not reach the daemon library")
    }

    fn file_size(&self, _: &std::path::Path) -> u64 {
        unreachable!("this test must not reach the daemon library")
    }

    fn dir_size(&self, _: &std::path::Path) -> u64 {
        unreachable!("this test must not reach the daemon library")
    }

    fn history_retention_days_on_disk(&self, _: &std::path::Path) -> Option<u32> {
        unreachable!("this test must not reach the daemon library")
    }

    fn history_cutoff(&self, _: chrono::DateTime<chrono::Utc>, _: u32) -> i64 {
        unreachable!("this test must not reach the daemon library")
    }

    async fn backup_create(
        &self,
        _: &std::path::Path,
        _: Option<&std::path::Path>,
        _: &std::path::Path,
        _: bool,
    ) -> anyhow::Result<mxr_store::backup::BackupManifest> {
        unreachable!("this test must not reach the daemon library")
    }

    async fn backup_inspect(
        &self,
        _: &std::path::Path,
    ) -> anyhow::Result<mxr_store::backup::BackupManifest> {
        unreachable!("this test must not reach the daemon library")
    }

    async fn backup_restore(
        &self,
        _: &std::path::Path,
        _: &std::path::Path,
        _: bool,
    ) -> anyhow::Result<mxr_store::backup::BackupManifest> {
        unreachable!("this test must not reach the daemon library")
    }

    fn account_configs(&self) -> Result<Vec<mxr_protocol::AccountConfigData>, String> {
        unreachable!("this test must not reach the daemon library")
    }

    fn repair_account_config(
        &self,
        _: mxr_protocol::AccountConfigData,
    ) -> mxr_protocol::AccountOperationResult {
        unreachable!("this test must not reach the daemon library")
    }

    fn check_llm_fallback(&self, _: &mxr_config::LlmConfig) -> Result<(), String> {
        unreachable!("this test must not reach the daemon library")
    }

    fn clean_llm_key(&self, _: &str) -> Result<String, String> {
        unreachable!("this test must not reach the daemon library")
    }
}
