use crate::chrome::{MessageGroupView, MessageRowView};
use mxr_core::{MessageBody, SearchMode, Thread};
use mxr_protocol::{BodyFailure, SearchDegradedReason, SearchExplain, ThreadSummaryData};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub(crate) struct MailboxResponse {
    #[schema(value_type = crate::openapi_schemas::ShellHeaderView)]
    pub(super) shell: serde_json::Value,
    #[schema(value_type = crate::openapi_schemas::SidebarView)]
    pub(super) sidebar: serde_json::Value,
    pub(super) mailbox: MailboxPage,
}

#[derive(Serialize, ToSchema)]
pub(super) struct MailboxPage {
    #[serde(rename = "lensLabel")]
    pub(super) lens_label: String,
    pub(super) view: crate::request_types::MailboxView,
    pub(super) counts: MailboxCounts,
    pub(super) has_more: bool,
    pub(super) next_offset: Option<u32>,
    pub(super) groups: Vec<MessageGroupView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) degraded: Option<DegradedSearchView>,
}

#[derive(Serialize, ToSchema)]
pub(super) struct MailboxCounts {
    pub(super) unread: u64,
    pub(super) total: u64,
}

#[derive(Serialize, ToSchema)]
pub(super) struct DegradedSearchView {
    pub(super) reason: SearchDegradedReason,
    pub(super) searched_fields: Vec<String>,
    pub(super) notice: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct SearchPage {
    pub(super) scope: String,
    pub(super) sort: String,
    pub(super) mode: SearchMode,
    pub(super) total: u32,
    pub(super) has_more: bool,
    pub(super) next_offset: Option<u32>,
    pub(super) groups: Vec<MessageGroupView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<SearchExplain>)]
    pub(super) explain: Option<Option<SearchExplain>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) degraded: Option<DegradedSearchView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) llm_calls: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) prompt_version: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ThreadResponse {
    pub(super) thread: Thread,
    pub(super) messages: Vec<MessageRowView>,
    pub(super) bodies: Vec<MessageBody>,
    pub(super) body_failures: Vec<BodyFailure>,
    pub(super) summary: Option<ThreadSummaryData>,
    pub(super) reader_mode: String,
    pub(super) right_rail: ThreadContextView,
    pub(super) total_messages: u32,
    pub(super) has_earlier: bool,
    pub(super) earlier_before: Option<String>,
    pub(super) has_later: bool,
    pub(super) later_after: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(super) struct ThreadContextView {
    pub(super) title: String,
    pub(super) items: Vec<String>,
}

impl From<(u32, u32)> for MailboxCounts {
    fn from((unread, total): (u32, u32)) -> Self {
        Self {
            unread: unread.into(),
            total: total.into(),
        }
    }
}

impl From<mxr_protocol::SearchDegraded> for DegradedSearchView {
    fn from(degraded: mxr_protocol::SearchDegraded) -> Self {
        Self {
            notice: degraded.notice(),
            reason: degraded.reason,
            searched_fields: degraded.searched_fields,
        }
    }
}
