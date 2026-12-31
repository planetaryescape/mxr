//! Pairing authority foundation. These operations do not expose remote mail.
use mxr_core::{
    HostAuthority, PendingBrowserApproval, PendingPairing, RegisteredClient, RemoteBrowserSession,
    RemoteCapability, RemotePasskeyRecord, RemotePasskeyStored, RemoteSecret,
};
use serde::{Deserialize, Serialize};

mod workflow_policy;
pub use workflow_policy::{remote_admin_allowed, remote_ai_allowed, remote_triage_allowed};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "action", deny_unknown_fields)]
pub enum RemoteRequest {
    /// Authenticated lease refresh; closing a surface never deregisters its installation.
    TouchSession {
        client_id: String,
        mail_secret: RemoteSecret,
        session_id: String,
        surface: String,
    },
    CloseSession {
        client_id: String,
        mail_secret: RemoteSecret,
        session_id: String,
    },
    Sessions,
    Drain {
        dry_run: bool,
        deadline_seconds: u32,
    },
    ResumeHosting,
    IssueBrowserCode {
        client_id: String,
        mail_secret: RemoteSecret,
    },
    ClaimBrowserCode {
        code: RemoteSecret,
        #[serde(default)]
        replace_session: Option<(String, RemoteSecret)>,
    },
    CreateAccessKey {
        name: String,
        capabilities: Vec<RemoteCapability>,
    },
    AccessKeys,
    ClaimBrowserKey {
        client_id: String,
        mail_secret: RemoteSecret,
        #[serde(default)]
        replace_session: Option<(String, RemoteSecret)>,
    },
    Status,
    Pairings,
    Clients,
    StartPairing {
        name: String,
        capabilities: Vec<RemoteCapability>,
        mail_verifier: RemoteSecret,
        cleanup_verifier: RemoteSecret,
    },
    ApprovePairing {
        request_id: String,
        dry_run: bool,
    },
    ClaimPairing {
        request_id: String,
        mail_secret: RemoteSecret,
        cleanup_secret: RemoteSecret,
    },
    Authenticate {
        client_id: String,
        mail_secret: RemoteSecret,
    },
    RevokeClient {
        client_id: String,
        dry_run: bool,
    },
    GrantClient {
        client_id: String,
        capabilities: Vec<RemoteCapability>,
        dry_run: bool,
    },
    AbandonPairing {
        cleanup_secret: RemoteSecret,
    },
    Cleanup {
        client_id: String,
        cleanup_secret: RemoteSecret,
    },
    ListPasskeys,
    GetPasskey {
        credential_id: String,
    },
    HasPasskeys,
    RegisterPasskey {
        record: RemotePasskeyRecord,
        passkey_json: String,
    },
    CompletePasskeyAuth {
        credential_id: String,
        expected_passkey_json: String,
        passkey_json: String,
        backed_up: bool,
        #[serde(default)]
        replace_session: Option<(String, RemoteSecret)>,
    },
    RenamePasskey {
        credential_id: String,
        name: String,
    },
    DeletePasskey {
        credential_id: String,
    },
    StartBrowserApproval {
        device_name: String,
    },
    ListBrowserApprovals,
    ApproveBrowserApproval {
        request_id: String,
        approved_by: String,
    },
    RejectBrowserApproval {
        request_id: String,
    },
    CancelBrowserApproval {
        request_id: String,
        claim_secret: RemoteSecret,
    },
    RevokeBrowserSession {
        session_id: String,
        mail_secret: RemoteSecret,
    },
    PollBrowserApproval {
        request_id: String,
        claim_secret: RemoteSecret,
        #[serde(default)]
        replace_session: Option<(String, RemoteSecret)>,
    },
    RejectPairing {
        request_id: String,
    },
    IssueQrTicket {
        created_by: String,
    },
    ClaimQrTicket {
        ticket: RemoteSecret,
        label: String,
        #[serde(default)]
        replace_session: Option<(String, RemoteSecret)>,
    },
    BrowserSessions,
    EndBrowserSession {
        session_id: String,
    },
}
impl RemoteRequest {
    pub fn is_local_admin(&self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::Sessions
                | Self::Drain { .. }
                | Self::ResumeHosting
                | Self::Pairings
                | Self::Clients
                | Self::CreateAccessKey { .. }
                | Self::AccessKeys
                | Self::ApprovePairing { .. }
                | Self::RevokeClient { .. }
                | Self::GrantClient { .. }
                | Self::ListPasskeys
                | Self::GetPasskey { .. }
                | Self::HasPasskeys
                | Self::RegisterPasskey { .. }
                | Self::CompletePasskeyAuth { .. }
                | Self::RenamePasskey { .. }
                | Self::DeletePasskey { .. }
                | Self::StartBrowserApproval { .. }
                | Self::ListBrowserApprovals
                | Self::ApproveBrowserApproval { .. }
                | Self::RejectBrowserApproval { .. }
                | Self::CancelBrowserApproval { .. }
                | Self::RevokeBrowserSession { .. }
                | Self::PollBrowserApproval { .. }
                | Self::RejectPairing { .. }
                | Self::IssueQrTicket { .. }
                | Self::ClaimQrTicket { .. }
                | Self::BrowserSessions
                | Self::EndBrowserSession { .. }
        )
    }
    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::Sessions
                | Self::Drain { dry_run: true, .. }
                | Self::Pairings
                | Self::Clients
                | Self::AccessKeys
                | Self::ApprovePairing { dry_run: true, .. }
                | Self::RevokeClient { dry_run: true, .. }
                | Self::GrantClient { dry_run: true, .. }
                | Self::Authenticate { .. }
                | Self::ListPasskeys
                | Self::GetPasskey { .. }
                | Self::HasPasskeys
                | Self::ListBrowserApprovals
                | Self::BrowserSessions
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "result")]
pub enum RemoteResponse {
    Sessions {
        status: RemoteSessions,
    },
    Drain {
        status: RemoteSessions,
        registered_clients: u64,
        scheduled_sends: u64,
        scheduled_snoozes: u64,
        scheduled_reminders: u64,
        active_jobs: u64,
        active_assistant_turns: u64,
        dry_run: bool,
    },
    BrowserCode {
        code: RemoteSecret,
        expires_at: i64,
    },
    AccessKey {
        client: RegisteredClient,
        access_key: RemoteSecret,
    },
    BrowserSession {
        session_id: String,
        mail_secret: RemoteSecret,
        expires_at: i64,
    },
    Status {
        authority: HostAuthority,
    },
    Pairings {
        pairings: Vec<PendingPairing>,
    },
    Clients {
        clients: Vec<RegisteredClient>,
    },
    Pairing {
        pairing: PendingPairing,
        dry_run: bool,
    },
    Client {
        client: RegisteredClient,
        dry_run: bool,
    },
    Cleaned {
        client_id: String,
    },
    Passkeys {
        passkeys: Vec<RemotePasskeyStored>,
        workspace_id: Option<String>,
    },
    Passkey {
        passkey: Option<RemotePasskeyStored>,
    },
    HasPasskeys {
        has_passkeys: bool,
        workspace_id: Option<String>,
    },
    PasskeyRecord {
        passkey: RemotePasskeyRecord,
    },
    Deleted,
    BrowserApprovalStarted {
        approval: PendingBrowserApproval,
        claim_secret: RemoteSecret,
    },
    BrowserApprovals {
        approvals: Vec<PendingBrowserApproval>,
    },
    BrowserApproval {
        approval: PendingBrowserApproval,
    },
    BrowserApprovalPoll {
        status: String,
        session_id: Option<String>,
        mail_secret: Option<RemoteSecret>,
        expires_at: Option<i64>,
    },
    QrTicket {
        ticket: RemoteSecret,
        expires_at: i64,
    },
    BrowserSessions {
        sessions: Vec<RemoteBrowserSession>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemotePresence {
    pub client_id: String,
    pub session_id: String,
    pub surface: String,
    pub last_seen_at: i64,
    pub expires_at: i64,
    pub active: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemoteSessions {
    pub boot_id: String,
    pub draining: bool,
    pub deadline_at: Option<i64>,
    pub in_flight: u64,
    pub sessions: Vec<RemotePresence>,
}

/// Remote mailbox read policy.
/// Deliberately enumerate operations: categories include private diagnostics/exports.
/// Peers older than this protocol reject `RemoteCapability::RemoteAdmin`.
pub const REMOTE_ADMIN_PROTOCOL_VERSION: u32 = 39;

/// Peers older than this protocol cannot decode an unsubscribe page handoff.
pub const UNSUBSCRIBE_PAGE_PROTOCOL_VERSION: u32 = 39;

/// HTTP header a remote client sends to declare its IPC protocol version.
pub const PEER_PROTOCOL_HEADER: &str = "x-mxr-protocol";

pub const PAIRING_WAITING_CODE: &str = "pairing_waiting";
pub const PAIRING_EXPIRED_CODE: &str = "pairing_expired";
pub const PAIRING_CLOSED_CODE: &str = "pairing_closed";

/// The protocol a remote HTTP client declared in `PEER_PROTOCOL_HEADER`.
/// A client that sends no valid header predates the header, so it gets the
/// oldest compatible protocol.
pub fn declared_peer_protocol(header: Option<&str>) -> u32 {
    header
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(crate::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION)
}

/// Remove grants a peer on `peer_protocol` cannot decode from a list.
pub fn project_capability_list_for_peer(
    capabilities: &mut Vec<RemoteCapability>,
    peer_protocol: u32,
) {
    if peer_protocol < REMOTE_ADMIN_PROTOCOL_VERSION {
        capabilities.retain(|capability| *capability != RemoteCapability::RemoteAdmin);
    }
}

/// Remove grants a peer on `peer_protocol` cannot decode from an authority
/// response.
pub fn project_remote_response_for_peer(response: &mut RemoteResponse, peer_protocol: u32) {
    let strip = |capabilities: &mut Vec<RemoteCapability>| {
        project_capability_list_for_peer(capabilities, peer_protocol);
    };
    match response {
        RemoteResponse::Clients { clients } => {
            for client in clients {
                strip(&mut client.capabilities);
            }
        }
        RemoteResponse::Client { client, .. } | RemoteResponse::AccessKey { client, .. } => {
            strip(&mut client.capabilities);
        }
        RemoteResponse::Pairings { pairings } => {
            for pairing in pairings {
                strip(&mut pairing.capabilities);
            }
        }
        RemoteResponse::Pairing { pairing, .. } => strip(&mut pairing.capabilities),
        _ => (),
    }
}

/// Rewrite an unsubscribe page handoff for a peer on `peer_protocol` that
/// cannot decode it. The peer gets the failure it understands, and the page
/// address goes in the error details.
pub fn project_unsubscribe_page_for_peer(response: &mut crate::Response, peer_protocol: u32) {
    const MESSAGE: &str = "Open the sender's unsubscribe page on this device to finish. The mxr host did not open it. Update mxr on this device to open it for you.";
    if peer_protocol >= UNSUBSCRIBE_PAGE_PROTOCOL_VERSION {
        return;
    }
    let crate::Response::Ok { data } = response else {
        return;
    };
    match data {
        crate::ResponseData::UnsubscribePage { url } => {
            *response = crate::Response::Error {
                message: MESSAGE.into(),
                kind: crate::IpcErrorKind::Provider,
                code: "unsubscribe_open_page".into(),
                retryable: false,
                details: Some(serde_json::json!({ "url": url })),
            };
        }
        crate::ResponseData::UnsubscribePurgeResult { result } => {
            result.open_url = None;
            if result.status == crate::UnsubscribePurgeStatusData::OpenPage {
                result.status = crate::UnsubscribePurgeStatusData::Failed;
                result.error = Some(MESSAGE.into());
            }
        }
        _ => (),
    }
}

/// Remove grants a peer on `peer_protocol` cannot decode from a response.
pub fn project_capabilities_for_peer(response: &mut crate::Response, peer_protocol: u32) {
    if peer_protocol >= REMOTE_ADMIN_PROTOCOL_VERSION {
        return;
    }
    let crate::Response::Ok { data } = response else {
        return;
    };
    let strip = |capabilities: &mut Vec<RemoteCapability>| {
        project_capability_list_for_peer(capabilities, peer_protocol);
    };
    match data {
        crate::ResponseData::RemoteReady { capabilities, .. } => strip(capabilities),
        crate::ResponseData::RemoteAuthority { response } => {
            project_remote_response_for_peer(response, peer_protocol);
        }
        _ => (),
    }
}

pub fn remote_read_allowed(request: &crate::Request) -> bool {
    matches!(
        request,
        crate::Request::GetArchiveWorkspace
            | crate::Request::ListAccounts
            | crate::Request::ListThreads { .. }
            | crate::Request::GetHeaders { .. }
            | crate::Request::GetHtmlImageAssets { .. }
            | crate::Request::ReadInlineImage { .. }
            | crate::Request::GetInvite { .. }
            | crate::Request::ListInvites { .. }
            | crate::Request::ListCalendarEvents { .. }
            | crate::Request::ExportCalendarIcs { .. }
            | crate::Request::GetCalDavStatus
            | crate::Request::ListCalDavEvents { .. }
            | crate::Request::PushCalendarEventCalDav { dry_run: true, .. }
            | crate::Request::DeleteCalendarEventCalDav { dry_run: true, .. }
            | crate::Request::ListCategories { .. }
            | crate::Request::ListCategoryMessages { .. }
            | crate::Request::GetCategoryMemberships { .. }
            | crate::Request::PreviewCategoryName { .. }
            | crate::Request::ExplainCategoryMembership { .. }
            | crate::Request::ListSavedSearches
            | crate::Request::ListSavedSearchUnreadCounts
            | crate::Request::RunSavedSearch { .. }
            | crate::Request::ListSubscriptions { .. }
            | crate::Request::GetStatus
            | crate::Request::GetDaemonIdentity
            | crate::Request::GetEventChanges { .. }
            | crate::Request::GetSyncStatus { .. }
            | crate::Request::GetFreshness { .. }
            | crate::Request::SearchAggregation { .. }
            | crate::Request::GetArchiveOperation { .. }
            | crate::Request::GetJob { .. }
            | crate::Request::ListJobs
            | crate::Request::ListSnoozed
            | crate::Request::ListReplyQueue
            | crate::Request::ListScheduledSends { .. }
            | crate::Request::ListDeliveries { .. }
            | crate::Request::GetDelivery { .. }
            | crate::Request::GetSenderProfile { .. }
            | crate::Request::ListSenders { .. }
            | crate::Request::ListCommitments { .. }
            | crate::Request::ListScreenerQueue { .. }
            | crate::Request::ListScreenerDecisions { .. }
            | crate::Request::ResolveTime { .. }
            | crate::Request::GetThreadContext { .. }
            | crate::Request::GetDesk { .. }
            | crate::Request::GetTodoRunway { .. }
            | crate::Request::ListTodos { .. }
            | crate::Request::GetTodo { .. }
            | crate::Request::GetTodoPaymentDetails { .. }
            | crate::Request::GetTodoCatchup { .. }
            | crate::Request::GetKeymap
            | crate::Request::GetLlmStatus
            | crate::Request::GetSemanticStatus
            | crate::Request::GetNotificationChimes
            | crate::Request::GetModeGuide { .. }
            | crate::Request::GetNow { .. }
            | crate::Request::GetRail { .. }
            | crate::Request::GetModeMembership { .. }
            | crate::Request::GetThreadPreviews { .. }
            | crate::Request::GetArrivals { .. }
            | crate::Request::ListArrivals { .. }
            | crate::Request::GetArrivalModes { .. }
            | crate::Request::ListCorrections { .. }
            | crate::Request::ListMessages { .. }
            | crate::Request::GetPerson { .. }
            | crate::Request::ListMergeSuggestions { .. }
            | crate::Request::ListRecords { .. }
            | crate::Request::ListRecordSubscriptions { .. }
            | crate::Request::GetRecord { .. }
            | crate::Request::GetReadingEdition { .. }
            | crate::Request::GetReadingItem { .. }
            | crate::Request::ListOneTimeCodes { .. }
            | crate::Request::GetUpdatesDigest { .. }
            | crate::Request::ListPlace { .. }
            | crate::Request::GetMessageKind { .. }
            | crate::Request::GetThreadGists {
                generate: false,
                ..
            }
            | crate::Request::ListActivity { .. }
            | crate::Request::CountActivity { .. }
            | crate::Request::ListStorageBreakdown { .. }
            | crate::Request::ListLargestMessages { .. }
            | crate::Request::ListStaleThreads { .. }
            | crate::Request::ListContactAsymmetry { .. }
            | crate::Request::ListContactDecay { .. }
            | crate::Request::ListResponseTime { .. }
            | crate::Request::Wrapped { .. }
            | crate::Request::ListCadenceDrift { .. }
            | crate::Request::ListCadenceWatch { .. }
            | crate::Request::GetRemoteReady
            | crate::Request::Ping
            | crate::Request::Search { .. }
            | crate::Request::Count { .. }
            | crate::Request::GetBody { .. }
            | crate::Request::ListBodies { .. }
            | crate::Request::ListLabels { .. }
            | crate::Request::SystemMailboxCounts { .. }
            | crate::Request::ListEnvelopes { .. }
            | crate::Request::ListEnvelopesByIds { .. }
            | crate::Request::GetEnvelope { .. }
            | crate::Request::GetThread { .. }
            | crate::Request::GetAttachmentTransferMetadata { .. }
            | crate::Request::ReadAttachmentChunk { .. }
    )
}

/// Registration-wide send authority is deliberately narrower than IPC categories.
pub fn remote_send_allowed(request: &crate::Request) -> bool {
    matches!(
        request,
        crate::Request::PrepareForward { .. }
            | crate::Request::RespondInvite { .. }
            | crate::Request::PushCalendarEventCalDav { .. }
            | crate::Request::DeleteCalendarEventCalDav { .. }
            | crate::Request::PrepareInviteResponse { .. }
            | crate::Request::MarkInviteAnswered { .. }
            | crate::Request::ScheduleSend { .. }
            | crate::Request::CancelScheduledSend { .. }
            | crate::Request::ListAccounts
            | crate::Request::GetArchiveWorkspace
            | crate::Request::PrepareReply { .. }
            | crate::Request::EnsureReplyDraft { .. }
            | crate::Request::SetReplyDraftAudience { .. }
            | crate::Request::ResolveSignature { .. }
            | crate::Request::ResolveSendFrom { .. }
            | crate::Request::ListSnippets
            | crate::Request::SetSnippet { .. }
            | crate::Request::DeleteSnippet { .. }
            | crate::Request::ListSignatures
            | crate::Request::ListSignatureDefaults
            | crate::Request::SetSignature { .. }
            | crate::Request::DeleteSignature { .. }
            | crate::Request::SetSignatureDefault { .. }
            | crate::Request::ClearSignatureDefault { .. }
            | crate::Request::ListAccountAddresses { .. }
            | crate::Request::ListDrafts
            | crate::Request::ListDraftSyncStatuses { .. }
            | crate::Request::GetDraft { .. }
            | crate::Request::GetDraftSyncStatus { .. }
            | crate::Request::SaveDraft { .. }
            | crate::Request::UpdateDraft { .. }
            | crate::Request::SaveDraftToServer { .. }
            | crate::Request::RetryDraftSync { .. }
            | crate::Request::ResolveDraftConflict { .. }
            | crate::Request::DeleteDraft { .. }
            | crate::Request::PreviewDraft { .. }
            | crate::Request::CheckDraftSafety { .. }
            | crate::Request::PreviewDraftAttachment { .. }
            | crate::Request::BeginDraftAttachment { .. }
            | crate::Request::WriteDraftAttachmentChunk { .. }
            | crate::Request::FinalizeDraftAttachment { .. }
            | crate::Request::SendDraft { .. }
            | crate::Request::SendStoredDraft { .. }
            | crate::Request::GetSendOutcome { .. }
            | crate::Request::RecoverSendOutcome { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_policy_denies_admin_and_credential_wrappers() {
        for request in [
            crate::Request::GetLlmConfig,
            crate::Request::ListAccountsConfig,
            crate::Request::GetRecoveryStatus,
            crate::Request::GetDoctorReport,
            crate::Request::Shutdown,
            crate::Request::RemoteAuthority {
                request: RemoteRequest::Clients,
            },
        ] {
            assert!(!remote_read_allowed(&request));
        }
        assert!(remote_read_allowed(&crate::Request::GetEnvelope {
            message_id: mxr_core::MessageId::new()
        }));
        assert!(remote_read_allowed(&crate::Request::Count {
            query: "subject:fixture".into(),
            account_id: None,
            mode: None,
        }));
        let reply_preview = crate::Request::EnsureReplyDraft {
            message_id: mxr_core::MessageId::new(),
            reply_all: false,
            dry_run: true,
        };
        assert!(!remote_read_allowed(&reply_preview));
        assert!(remote_send_allowed(&reply_preview));
        assert!(remote_send_allowed(
            &crate::Request::SetReplyDraftAudience {
                draft_id: mxr_core::DraftId::new(),
                reply_all: true,
                expected_revision: 1,
                dry_run: true,
            }
        ));
    }
    #[test]
    fn credentials_redact_and_forged_context_fails() {
        let secret = RemoteSecret::new("f".repeat(64));
        let request = RemoteRequest::Authenticate {
            client_id: "client".into(),
            mail_secret: secret,
        };
        assert!(!format!("{request:?}").contains(&"f".repeat(64)));
        let json = serde_json::json!({"action":"Authenticate", "client_id":"client", "mail_secret":"secret", "context":{"admin":true}});
        assert!(serde_json::from_value::<RemoteRequest>(json).is_err());
        for invalid in [
            serde_json::json!({"action":"StartPairing","name":"fixture","capabilities":["mail_compose"],"mail_verifier":"a","cleanup_verifier":"b"}),
            serde_json::json!({"action":"ClaimPairing","request_id":"fixture","mail_secret":42,"cleanup_secret":"b"}),
            serde_json::json!({"action":"ApprovePairing","request_id":"fixture"}),
        ] {
            assert!(serde_json::from_value::<RemoteRequest>(invalid).is_err());
        }
    }
}

#[cfg(test)]
mod compatibility_tests {
    #[test]
    fn old_readiness_decodes_for_an_actionable_protocol_failure_without_advertising_writes(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let data: crate::ResponseData = serde_json::from_value(serde_json::json!({
            "kind":"RemoteReady", "protocol_version":14, "host_id":"old-host", "client_id":"reader",
            "workspace":{"workspace_id":"workspace","recovery_generation":"generation"}
        }))?;
        let crate::ResponseData::RemoteReady {
            capabilities,
            draft_attachment_upload_supported,
            draft_revision_supported,
            send_outcome_supported,
            protocol_version,
            min_protocol_version,
            ..
        } = data
        else {
            return Err("Expected remote readiness".into());
        };
        assert!(capabilities.is_empty());
        assert!(
            !draft_attachment_upload_supported
                && !draft_revision_supported
                && !send_outcome_supported
        );
        assert_ne!(protocol_version, crate::IPC_PROTOCOL_VERSION);
        assert_eq!(min_protocol_version, None);
        assert!(!crate::is_ipc_protocol_compatible(
            crate::IPC_PROTOCOL_VERSION,
            crate::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
            protocol_version,
            min_protocol_version.unwrap_or(protocol_version),
        ));
        Ok(())
    }
}

#[cfg(test)]
mod workflow_policy_tests {
    use super::*;
    #[test]
    fn host_views_read_with_mail_read_change_with_triage_and_activity_controls_need_admin() {
        let account_id = mxr_core::AccountId::new();
        for request in [
            crate::Request::ListActivity {
                filter: crate::ActivityFilter::default(),
                limit: 10,
                cursor: None,
            },
            crate::Request::CountActivity {
                filter: crate::ActivityFilter::default(),
            },
            crate::Request::ListLargestMessages {
                account_id: None,
                since_days: None,
                limit: 10,
            },
            crate::Request::Wrapped {
                account_id: None,
                since_unix: 0,
                until_unix: 1,
                label: "wrapped".into(),
            },
            crate::Request::ListCadenceDrift {
                account_id: account_id.clone(),
            },
            crate::Request::ListCadenceWatch {
                account_id: account_id.clone(),
            },
        ] {
            assert!(remote_read_allowed(&request), "{request:?}");
            assert!(!remote_triage_allowed(&request), "{request:?}");
        }
        for request in [
            crate::Request::RedactActivity {
                ids: vec![1],
                filter: None,
                dry_run: true,
            },
            crate::Request::PauseActivity { until_ts: None },
            crate::Request::ResumeActivity,
        ] {
            assert!(!remote_read_allowed(&request), "{request:?}");
            assert!(!remote_triage_allowed(&request), "{request:?}");
            assert!(remote_admin_allowed(&request), "{request:?}");
        }
        for request in [
            crate::Request::RebuildAnalytics,
            crate::Request::WatchCadence {
                account_id: account_id.clone(),
                email: "a@example.com".into(),
                expected_days: None,
                note: None,
                allow_list_sender: false,
            },
            crate::Request::UnwatchCadence {
                account_id: account_id.clone(),
                email: "a@example.com".into(),
            },
            crate::Request::ScanDeliveries {
                account_id: None,
                since_days: None,
                dry_run: true,
            },
        ] {
            assert!(!remote_read_allowed(&request), "{request:?}");
            assert!(remote_triage_allowed(&request), "{request:?}");
            assert!(!remote_admin_allowed(&request), "{request:?}");
        }
        for request in [
            crate::Request::ExportActivity {
                filter: crate::ActivityFilter::default(),
                format: crate::ActivityExportFormat::Json,
                path: None,
            },
            crate::Request::PruneActivity {
                before_ts: 0,
                tier: None,
                dry_run: true,
            },
        ] {
            assert!(!remote_read_allowed(&request));
            assert!(!remote_triage_allowed(&request));
            assert!(!remote_admin_allowed(&request));
        }
    }
    #[test]
    fn admin_policy_covers_device_management_and_nothing_that_mints_owner_sessions() {
        for inner in [
            RemoteRequest::Clients,
            RemoteRequest::AccessKeys,
            RemoteRequest::CreateAccessKey {
                name: "phone".into(),
                capabilities: vec![mxr_core::RemoteCapability::MailRead],
            },
            RemoteRequest::RevokeClient {
                client_id: "c".into(),
                dry_run: true,
            },
            RemoteRequest::Pairings,
            RemoteRequest::ApprovePairing {
                request_id: "p".into(),
                dry_run: true,
            },
            RemoteRequest::RejectPairing {
                request_id: "p".into(),
            },
            RemoteRequest::ListBrowserApprovals,
            RemoteRequest::ApproveBrowserApproval {
                request_id: "b".into(),
                approved_by: "phone".into(),
            },
            RemoteRequest::RejectBrowserApproval {
                request_id: "b".into(),
            },
            RemoteRequest::ListPasskeys,
            RemoteRequest::DeletePasskey {
                credential_id: "k".into(),
            },
        ] {
            let request = crate::Request::RemoteAuthority { request: inner };
            assert!(remote_admin_allowed(&request), "{request:?}");
            assert!(!remote_read_allowed(&request));
            assert!(!remote_triage_allowed(&request));
            assert!(!remote_send_allowed(&request));
            assert!(!remote_ai_allowed(&request));
        }
        for inner in [
            RemoteRequest::Status,
            RemoteRequest::Sessions,
            RemoteRequest::Drain {
                dry_run: true,
                deadline_seconds: 1,
            },
            RemoteRequest::ResumeHosting,
            RemoteRequest::GrantClient {
                client_id: "c".into(),
                capabilities: vec![mxr_core::RemoteCapability::RemoteAdmin],
                dry_run: true,
            },
            RemoteRequest::IssueQrTicket {
                created_by: "phone".into(),
            },
            RemoteRequest::StartBrowserApproval {
                device_name: "phone".into(),
            },
            RemoteRequest::GetPasskey {
                credential_id: "k".into(),
            },
            RemoteRequest::RenamePasskey {
                credential_id: "k".into(),
                name: "n".into(),
            },
        ] {
            assert!(inner.is_local_admin(), "{inner:?}");
            assert!(!remote_admin_allowed(&crate::Request::RemoteAuthority {
                request: inner
            }));
        }
    }
    #[test]
    fn host_configuration_needs_admin_and_no_mail_grant() {
        let account = crate::AccountConfigData {
            key: "work".into(),
            name: "Work".into(),
            email: "work@example.com".into(),
            enabled: true,
            sync: None,
            send: None,
            is_default: false,
            color: None,
            tag: None,
        };
        let session_id = crate::AuthSessionId("s".into());
        let account_id = mxr_core::AccountId::new();
        for request in [
            crate::Request::StartAuthSession {
                account: account.clone(),
                reauthorize: true,
                flow: crate::AuthFlowData::Auto,
                redirect_port: Some(4000),
            },
            crate::Request::GetAuthSession {
                session_id: session_id.clone(),
            },
            crate::Request::CancelAuthSession {
                session_id: session_id.clone(),
            },
            crate::Request::CompleteAuthSession {
                session_id,
                save_account: true,
                authorization: None,
            },
            crate::Request::AuthorizeAccountConfig {
                account: account.clone(),
                reauthorize: false,
            },
            crate::Request::UpsertAccountConfig {
                account: account.clone(),
            },
            crate::Request::TestAccountConfig {
                account: account.clone(),
            },
            crate::Request::DiscoverAccountSettings {
                email: "person@example.com".into(),
            },
            crate::Request::RepairAccountConfig { account },
            crate::Request::DisableAccountConfig { key: "work".into() },
            crate::Request::RemoveAccountConfig {
                key: "work".into(),
                purge_local_data: false,
                dry_run: true,
            },
            crate::Request::SetDefaultAccount { key: "work".into() },
            crate::Request::SetAccountIdentity {
                key: "work".into(),
                color: None,
                tag: Some("W".into()),
                dry_run: false,
            },
            crate::Request::AddAccountAddress {
                account_id: account_id.clone(),
                email: "alias@example.com".into(),
                primary: false,
                dry_run: false,
            },
            crate::Request::RemoveAccountAddress {
                account_id: account_id.clone(),
                email: "alias@example.com".into(),
                dry_run: false,
            },
            crate::Request::SetPrimaryAccountAddress {
                account_id,
                email: "alias@example.com".into(),
            },
            crate::Request::SetAssistantModel {
                model: "local".into(),
                dry_run: false,
            },
            crate::Request::EnableSemantic { enabled: true },
            crate::Request::BackfillSemantic,
            crate::Request::ReindexSemantic { force: false },
            crate::Request::InstallSemanticProfile {
                profile: mxr_core::SemanticProfile::BgeSmallEnV15,
            },
            crate::Request::UseSemanticProfile {
                profile: mxr_core::SemanticProfile::BgeSmallEnV15,
            },
        ] {
            assert!(remote_admin_allowed(&request), "{request:?}");
            assert!(!remote_read_allowed(&request), "{request:?}");
            assert!(!remote_send_allowed(&request), "{request:?}");
            assert!(!remote_triage_allowed(&request), "{request:?}");
            assert!(!remote_ai_allowed(&request), "{request:?}");
        }
        assert!(remote_read_allowed(&crate::Request::GetSemanticStatus));
        assert!(!remote_read_allowed(&crate::Request::ListAccountsConfig));
        for request in [
            crate::Request::ListCompanionApps,
            crate::Request::InstallCompanionApp {
                app: crate::CompanionAppIdData::EmailTodos,
            },
        ] {
            assert!(!remote_read_allowed(&request));
            assert!(!remote_admin_allowed(&request));
        }
        assert!(!remote_admin_allowed(&crate::Request::ListAccountsConfig));
    }
    #[test]
    fn generation_needs_ai_and_mutations_need_triage() {
        let read = crate::Request::GetThreadGists {
            thread_ids: vec![],
            generate: false,
            automated: false,
        };
        let generate = crate::Request::GetThreadGists {
            thread_ids: vec![],
            generate: true,
            automated: true,
        };
        assert!(remote_read_allowed(&read));
        assert!(!remote_read_allowed(&generate));
        assert!(remote_ai_allowed(&generate));
        let mutation = crate::Request::Mutation {
            mutation: crate::MutationCommand::SetRead {
                message_ids: vec![],
                read: true,
            },
            client_correlation_id: None,
        };
        assert!(!remote_read_allowed(&mutation));
        assert!(!remote_ai_allowed(&mutation));
        assert!(!remote_send_allowed(&mutation));
        assert!(remote_triage_allowed(&mutation));
        for request in [
            crate::Request::Shutdown,
            crate::Request::GetLogs {
                limit: 10,
                level: None,
                search: None,
            },
            crate::Request::GetLlmConfig,
        ] {
            assert!(!remote_read_allowed(&request));
            assert!(!remote_send_allowed(&request));
            assert!(!remote_triage_allowed(&request));
            assert!(!remote_ai_allowed(&request));
        }
    }
}

#[cfg(test)]
mod peer_projection_tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    enum Protocol38Capability {
        #[serde(rename = "mail_read")]
        Read,
        #[serde(rename = "mail_send")]
        Send,
        #[serde(rename = "mail_triage")]
        Triage,
        #[serde(rename = "mail_ai")]
        Ai,
    }

    #[derive(Debug, Deserialize)]
    struct Protocol38Ready {
        capabilities: Vec<Protocol38Capability>,
    }

    fn ready() -> crate::Response {
        crate::Response::Ok {
            data: crate::ResponseData::RemoteReady {
                accepting_mail: true,
                shutdown_deadline_at: None,
                boot_id: "boot".into(),
                attachment_transfer_supported: true,
                capabilities: vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
                draft_attachment_upload_supported: true,
                draft_revision_supported: true,
                send_outcome_supported: true,
                protocol_version: crate::IPC_PROTOCOL_VERSION,
                min_protocol_version: Some(crate::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION),
                host_id: "host".into(),
                workspace: crate::ArchiveWorkspaceData {
                    workspace_id: "workspace".into(),
                    recovery_generation: "generation".into(),
                },
                client_id: "client".into(),
            },
        }
    }

    fn data_json(response: &crate::Response) -> serde_json::Value {
        match response {
            crate::Response::Ok { data } => serde_json::to_value(data).expect("readiness JSON"),
            crate::Response::Error { .. } => serde_json::Value::Null,
        }
    }

    #[test]
    fn a_protocol_38_peer_decodes_readiness_once_admin_is_projected_out() {
        let unprojected = ready();
        assert!(serde_json::from_value::<Protocol38Ready>(data_json(&unprojected)).is_err());

        let mut projected = ready();
        project_capabilities_for_peer(&mut projected, 38);
        let decoded: Protocol38Ready =
            serde_json::from_value(data_json(&projected)).expect("protocol 38 readiness");
        assert!(matches!(
            decoded.capabilities.as_slice(),
            [Protocol38Capability::Read]
        ));

        let mut current = ready();
        project_capabilities_for_peer(&mut current, REMOTE_ADMIN_PROTOCOL_VERSION);
        assert_eq!(data_json(&current), data_json(&ready()));
    }

    #[test]
    fn a_protocol_38_peer_sees_device_lists_without_the_admin_grant() {
        let admin = RegisteredClient {
            capabilities: vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
            client_id: "admin".into(),
            name: "admin".into(),
            created_at: 1,
            expires_at: 2,
            revoked_at: None,
        };
        let mut response = crate::Response::Ok {
            data: crate::ResponseData::RemoteAuthority {
                response: RemoteResponse::Clients {
                    clients: vec![admin.clone()],
                },
            },
        };
        project_capabilities_for_peer(&mut response, 38);
        assert!(matches!(
            response,
            crate::Response::Ok {
                data: crate::ResponseData::RemoteAuthority {
                    response: RemoteResponse::Clients { clients },
                },
            } if clients[0].capabilities == [RemoteCapability::MailRead]
        ));
    }

    #[test]
    fn a_missing_or_invalid_protocol_header_counts_as_the_oldest_compatible_peer() {
        assert_eq!(
            declared_peer_protocol(None),
            crate::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION
        );
        assert_eq!(
            declared_peer_protocol(Some("soon")),
            crate::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION
        );
        assert_eq!(declared_peer_protocol(Some(" 39 ")), 39);
    }

    #[test]
    fn a_protocol_38_peer_decodes_a_claimed_client_once_admin_is_projected_out() {
        #[derive(Debug, Deserialize)]
        struct Protocol38Client {
            capabilities: Vec<Protocol38Capability>,
        }
        let claimed = || RemoteResponse::Client {
            client: RegisteredClient {
                capabilities: vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
                client_id: "phone".into(),
                name: "phone".into(),
                created_at: 1,
                expires_at: 2,
                revoked_at: None,
            },
            dry_run: false,
        };
        let client_json = |response: &RemoteResponse| match response {
            RemoteResponse::Client { client, .. } => {
                serde_json::to_value(client).expect("client JSON")
            }
            _ => serde_json::Value::Null,
        };
        assert!(serde_json::from_value::<Protocol38Client>(client_json(&claimed())).is_err());

        let mut projected = claimed();
        project_remote_response_for_peer(&mut projected, 38);
        let decoded: Protocol38Client =
            serde_json::from_value(client_json(&projected)).expect("protocol 38 client");
        assert!(matches!(
            decoded.capabilities.as_slice(),
            [Protocol38Capability::Read]
        ));

        let mut current = claimed();
        project_remote_response_for_peer(&mut current, REMOTE_ADMIN_PROTOCOL_VERSION);
        assert_eq!(client_json(&current), client_json(&claimed()));
    }

    fn purge(status: crate::UnsubscribePurgeStatusData) -> crate::Response {
        crate::Response::Ok {
            data: crate::ResponseData::UnsubscribePurgeResult {
                result: crate::UnsubscribePurgeResultData {
                    address: "news@example.com".into(),
                    query: "from:news@example.com".into(),
                    account_id: None,
                    dry_run: false,
                    method: mxr_core::types::UnsubscribeMethod::HttpLink {
                        url: "https://example.com/unsubscribe".into(),
                    },
                    status,
                    message_count: 2,
                    archived_count: 2,
                    message_ids: Vec::new(),
                    mutation_id: None,
                    error: None,
                    preview_token: None,
                    open_url: Some("https://example.com/unsubscribe".into()),
                },
            },
        }
    }

    #[test]
    fn a_protocol_38_peer_gets_a_failure_it_can_decode_instead_of_an_unsubscribe_page() {
        let mut page = crate::Response::Ok {
            data: crate::ResponseData::UnsubscribePage {
                url: "https://example.com/unsubscribe".into(),
            },
        };
        project_unsubscribe_page_for_peer(&mut page, 38);
        assert!(matches!(
            &page,
            crate::Response::Error { code, details: Some(details), .. }
                if code == "unsubscribe_open_page"
                    && details["url"] == "https://example.com/unsubscribe"
        ));

        let mut opened = purge(crate::UnsubscribePurgeStatusData::OpenPage);
        project_unsubscribe_page_for_peer(&mut opened, 38);
        assert!(matches!(
            &opened,
            crate::Response::Ok {
                data: crate::ResponseData::UnsubscribePurgeResult { result },
            } if result.status == crate::UnsubscribePurgeStatusData::Failed
                && result.open_url.is_none()
                && result.archived_count == 2
        ));
        let json = data_json(&opened);
        assert_eq!(json["result"]["status"], "failed");
        assert!(json["result"].get("open_url").is_none());

        let mut current = purge(crate::UnsubscribePurgeStatusData::OpenPage);
        project_unsubscribe_page_for_peer(&mut current, UNSUBSCRIBE_PAGE_PROTOCOL_VERSION);
        assert_eq!(
            data_json(&current),
            data_json(&purge(crate::UnsubscribePurgeStatusData::OpenPage))
        );
    }
}
