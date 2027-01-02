//! Remote authority records, independent of transport and mail providers.
use serde::{Deserialize, Serialize};
use std::fmt;

/// Credential or verifier on the wire. Debug output never reveals its contents.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct RemoteSecret(String);
impl RemoteSecret {
    pub fn new(value: String) -> Self {
        Self(value)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for RemoteSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HostAuthority {
    /// Absent until the first pairing starts. Inspection never initializes authority.
    pub host_id: Option<String>,
    pub workspace_id: Option<String>,
    pub recovery_generation: Option<String>,
    /// Whether this build implements host serving; it does not report listener liveness.
    pub hosting_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PendingPairing {
    pub capabilities: Vec<RemoteCapability>,
    pub request_id: String,
    pub name: String,
    /// Both screens must display this exact verifier-bound challenge.
    pub challenge: String,
    pub expires_at: i64,
    pub approved: bool,
    pub failed_attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RegisteredClient {
    pub capabilities: Vec<RemoteCapability>,
    pub client_id: String,
    pub name: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RemoteCapability {
    MailRead,
    /// Draft, portable attachment and reviewed send operations explicitly approved by the host.
    MailSend,
    /// Mail organization, modes, todos and reviewed batch mutations.
    MailTriage,
    /// Mail intelligence through the host privacy policy and configured models.
    MailAi,
    RemoteAdmin,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemotePasskeyRecord {
    pub credential_id: String,
    pub user_id: String,
    pub name: String,
    pub aaguid: String,
    pub device_type: String,
    pub backed_up: bool,
    pub transports: Vec<String>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemotePasskeyStored {
    pub record: RemotePasskeyRecord,
    pub passkey_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemoteBrowserSession {
    pub session_id: String,
    pub label: String,
    pub passkey_id: Option<String>,
    pub parent_client_id: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PendingBrowserApproval {
    pub request_id: String,
    pub code: String,
    pub device_name: String,
    pub approved: bool,
    pub created_at: i64,
    pub expires_at: i64,
}
