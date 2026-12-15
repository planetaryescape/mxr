//! JSON-lines stdio protocol exchanged between `mail-conformance` and any client driver.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Request sent from the harness to the driver process (one JSON object per line).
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
    DownloadAttachment {
        message_id: String,
        filename: String,
    },
    ListThreads,
    Search {
        query: String,
    },
    Mutate {
        id: String,
        action: MutationAction,
    },
    SetKeywords {
        id: String,
        keywords: Vec<String>,
    },
    ListFolders,
    CreateFolder {
        name: String,
    },
    RenameFolder {
        old_name: String,
        new_name: String,
    },
    DeleteFolder {
        name: String,
    },
    MoveMessage {
        id: String,
        destination: String,
    },
    SaveDraft(DraftInput),
    UpdateDraft {
        draft_id: String,
        draft: DraftInput,
    },
    DeleteDraft {
        draft_id: String,
    },
    Send(SendInput),
    Reply(ReplyInput),
    ReplyAll(ReplyInput),
    Forward(ForwardInput),
    UnsubscribeExecute {
        message_id: String,
    },
    ExportMbox {
        #[serde(default)]
        folder: Option<String>,
    },
    ReplyInvite {
        message_id: String,
        status: String,
    },
    IdleCheck {
        timeout_ms: u64,
    },
    Teardown,
}

/// Connection parameters handed to a driver for one isolated test case.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupParams {
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub username: String,
    pub password: String,
    pub email: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub imap_tls: TlsMode,
    #[serde(default)]
    pub smtp_tls: TlsMode,
    #[serde(default)]
    pub auth_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cert_pem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cert_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop3_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop3_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jmap_url: Option<String>,
}

/// Transport security mode requested for one loopback test case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    #[default]
    Plain,
    ImplicitTls,
    #[serde(rename = "starttls", alias = "start_tls")]
    StartTls,
}

/// Standard mailbox mutation actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationAction {
    MarkRead,
    MarkUnread,
    Star,
    Unstar,
    Archive,
    Trash,
    MarkSpam,
    DeletePermanent,
}

/// Outbound attachment payload passed to send/draft/forward operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundAttachment {
    pub filename: String,
    pub content_type: String,
    pub data_base64: String,
}

/// Payload for saving or updating a draft.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftInput {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub attachments: Vec<OutboundAttachment>,
}

/// Payload for sending a new email.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendInput {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub html_body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<OutboundAttachment>,
}

/// Payload for replying or replying-all to an existing message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplyInput {
    pub message_id: String,
    pub body: String,
}

/// Payload for forwarding an existing message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForwardInput {
    pub message_id: String,
    pub to: Vec<String>,
    pub body: String,
}

/// Envelope returned by a driver for every request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverResponse {
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default)]
    pub error: Option<String>,
}

/// Capabilities declared by a client driver. Tests requiring undeclared capabilities skip cleanly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriverCapabilities {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub core: bool,
    #[serde(default)]
    pub flags: bool,
    #[serde(default)]
    pub folders: bool,
    #[serde(default)]
    pub folder_crud: bool,
    #[serde(default)]
    pub keywords: bool,
    #[serde(default)]
    pub attachments_download: bool,
    #[serde(default)]
    pub threading: bool,
    #[serde(default)]
    pub sync_recovery: bool,
    #[serde(default)]
    pub qresync: bool,
    #[serde(default)]
    pub idle: bool,
    #[serde(default)]
    pub search: bool,
    #[serde(default)]
    pub search_unread: bool,
    #[serde(default)]
    pub search_boolean: bool,
    #[serde(default)]
    pub search_attachment: bool,
    #[serde(default)]
    pub drafts: bool,
    #[serde(default)]
    pub draft_sync: bool,
    #[serde(default)]
    pub draft_crud: bool,
    #[serde(default)]
    pub send: bool,
    #[serde(default)]
    pub reply: bool,
    #[serde(default)]
    pub reply_all: bool,
    #[serde(default)]
    pub forward: bool,
    #[serde(default)]
    pub send_attachments: bool,
    #[serde(default)]
    pub tls: bool,
    #[serde(default)]
    pub starttls: bool,
    #[serde(default)]
    pub auth_strict: bool,
    #[serde(default)]
    pub eai_utf8: bool,
    #[serde(default)]
    pub unsubscribe: bool,
    #[serde(default)]
    pub unsubscribe_execute: bool,
    #[serde(default)]
    pub html_render: bool,
    #[serde(default)]
    pub auth_results: bool,
    #[serde(default)]
    pub mbox_export: bool,
    #[serde(default)]
    pub imip: bool,
    #[serde(default)]
    pub jmap: bool,
    #[serde(default)]
    pub pop3: bool,
    #[serde(default)]
    pub crypto_mime: bool,
}

impl DriverCapabilities {
    /// Returns true if the driver declares support for the named capability flag.
    pub fn has(&self, cap: &str) -> bool {
        match cap {
            "core" => self.core,
            "flags" => self.flags,
            "folders" => self.folders,
            "folder_crud" => self.folder_crud,
            "keywords" => self.keywords,
            "attachments_download" => self.attachments_download,
            "threading" => self.threading,
            "sync_recovery" => self.sync_recovery,
            "qresync" => self.qresync,
            "idle" => self.idle,
            "search" => self.search,
            "search_unread" => self.search_unread,
            "search_boolean" => self.search_boolean,
            "search_attachment" => self.search_attachment,
            "drafts" => self.drafts,
            "draft_sync" => self.draft_sync,
            "draft_crud" => self.draft_crud,
            "send" => self.send,
            "reply" => self.reply,
            "reply_all" => self.reply_all,
            "forward" => self.forward,
            "send_attachments" => self.send_attachments,
            "tls" => self.tls,
            "starttls" => self.starttls,
            "auth_strict" => self.auth_strict,
            "eai_utf8" => self.eai_utf8,
            "unsubscribe" => self.unsubscribe,
            "unsubscribe_execute" => self.unsubscribe_execute,
            "html_render" => self.html_render,
            "auth_results" => self.auth_results,
            "mbox_export" => self.mbox_export,
            "imip" => self.imip,
            "jmap" => self.jmap,
            "pop3" => self.pop3,
            "crypto_mime" => self.crypto_mime,
            _ => false,
        }
    }
}

/// Summary row returned by `list_messages` and `search`.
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
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub date: Option<String>,
}

/// Folder metadata returned by `list_folders`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderSummary {
    pub name: String,
    #[serde(default)]
    pub special_use: Option<String>,
    #[serde(default)]
    pub delimiter: Option<String>,
}

/// Attachment metadata returned by `read_message`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentSummary {
    pub filename: String,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Downloaded attachment payload returned by `download_attachment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadedAttachment {
    pub filename: String,
    pub data_base64: String,
}

/// Extracted `List-Unsubscribe` metadata returned by `read_message`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnsubscribeSummary {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub one_click: bool,
}

/// Extracted iCalendar invite metadata returned by `read_message`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarSummary {
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub uid: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

/// Extracted sender authentication verdict returned by `read_message`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthResultsSummary {
    #[serde(default)]
    pub dmarc: Option<String>,
    #[serde(default)]
    pub dkim: Option<String>,
    #[serde(default)]
    pub spf: Option<String>,
    #[serde(default)]
    pub trusted: bool,
}

/// Detailed message view returned by `read_message`.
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
    pub from_all: Vec<String>,
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub body_text: String,
    #[serde(default)]
    pub body_html: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentSummary>,
    #[serde(default)]
    pub inline_cids: Vec<String>,
    #[serde(default)]
    pub nested_messages: Vec<String>,
    #[serde(default)]
    pub unsubscribe: Option<UnsubscribeSummary>,
    #[serde(default)]
    pub calendar: Option<CalendarSummary>,
    #[serde(default)]
    pub auth_results: Option<AuthResultsSummary>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// Thread grouping returned by `list_threads`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadView {
    pub id: String,
    #[serde(default)]
    pub subject: String,
    pub message_ids: Vec<String>,
}

/// Result returned by `save_draft`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftReceipt {
    pub draft_id: String,
}

/// Result returned by `export_mbox`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MboxExport {
    pub mbox: String,
}
