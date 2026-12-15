//! Language-agnostic JSON-over-stdio driver protocol for `mail-conformance`.

use serde::{Deserialize, Serialize};

/// Outbound JSON request written as one line to the driver's stdin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DriverRequest {
    Capabilities,
    Setup(SetupParams),
    Sync,
    ListMessages {
        #[serde(default)]
        folder: Option<String>,
    },
    ReadMessage {
        id: String,
    },
    ListThreads,
    Search {
        query: String,
    },
    Mutate {
        id: String,
        action: MutationAction,
    },
    SaveDraft(DraftInput),
    Send(SendInput),
    Reply(ReplyInput),
    Teardown,
}

/// Ephemeral loopback IMAP/SMTP credentials handed to the driver during `setup`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupParams {
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub username: String,
    pub password: String,
    pub email: String,
}

/// Canonical mailbox mutation requested by a conformance test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationAction {
    MarkRead,
    MarkUnread,
    Star,
    Unstar,
    Archive,
    Trash,
}

/// Draft creation payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftInput {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
}

/// Outbound send payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendInput {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
}

/// Reply payload referencing a client message ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplyInput {
    pub message_id: String,
    pub body: String,
}

/// Inbound JSON response line read from the driver's stdout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverResponse {
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default)]
    pub error: Option<String>,
}

/// Declared app capabilities used to gate optional conformance profiles cleanly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriverCapabilities {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default = "default_true")]
    pub core: bool,
    #[serde(default)]
    pub flags: bool,
    #[serde(default)]
    pub folders: bool,
    #[serde(default)]
    pub threading: bool,
    #[serde(default)]
    pub sync_recovery: bool,
    #[serde(default)]
    pub search: bool,
    #[serde(default)]
    pub search_unread: bool,
    #[serde(default)]
    pub drafts: bool,
    #[serde(default)]
    pub draft_sync: bool,
    #[serde(default)]
    pub send: bool,
    #[serde(default)]
    pub reply: bool,
    #[serde(default)]
    pub unsubscribe: bool,
}

fn default_true() -> bool {
    true
}

/// Canonical message summary returned by `list_messages` and `search`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageSummary {
    pub id: String,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub is_unread: bool,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub folder: Option<String>,
}

/// Canonical full message detail returned by `read_message`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDetail {
    pub id: String,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub body_text: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentSummary>,
    #[serde(default)]
    pub unsubscribe: Option<UnsubscribeView>,
}

/// Attachment metadata extracted by the app under test.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentSummary {
    pub filename: String,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub size: Option<usize>,
}

/// Unsubscribe action metadata extracted by the app under test.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnsubscribeView {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub one_click: bool,
}

/// Canonical thread grouping returned by `list_threads`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadView {
    pub id: String,
    #[serde(default)]
    pub subject: String,
    pub message_ids: Vec<String>,
}

/// Result returned by `save_draft`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftResult {
    pub draft_id: String,
}
