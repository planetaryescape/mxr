use crate::chrome::{MessageGroupView, MessageRowView};
use mxr_core::{MessageBody, SearchMode, Thread};
use mxr_protocol::{BodyFailure, SearchDegradedReason, SearchExplain, ThreadSummaryData};
use utoipa::ToSchema;

#[derive(ToSchema)]
#[allow(dead_code)]
pub(crate) struct MailboxResponse {
    shell: serde_json::Value,
    sidebar: serde_json::Value,
    mailbox: MailboxPage,
}

#[derive(ToSchema)]
#[allow(dead_code)]
struct MailboxPage {
    #[schema(rename = "lensLabel")]
    lens_label: String,
    view: crate::request_types::MailboxView,
    counts: MailboxCounts,
    has_more: bool,
    next_offset: Option<u32>,
    groups: Vec<MessageGroupView>,
    degraded: Option<DegradedSearchView>,
}

#[derive(ToSchema)]
#[allow(dead_code)]
struct MailboxCounts {
    unread: u64,
    total: u64,
}

#[derive(ToSchema)]
#[allow(dead_code)]
struct DegradedSearchView {
    reason: SearchDegradedReason,
    searched_fields: Vec<String>,
    notice: String,
}

#[derive(ToSchema)]
#[allow(dead_code)]
pub(crate) struct SearchPage {
    scope: String,
    sort: String,
    mode: SearchMode,
    total: u32,
    has_more: bool,
    next_offset: Option<u32>,
    groups: Vec<MessageGroupView>,
    explain: Option<SearchExplain>,
    degraded: Option<DegradedSearchView>,
    llm_calls: Option<u32>,
    prompt_version: Option<String>,
}

#[derive(ToSchema)]
#[allow(dead_code)]
pub(crate) struct ThreadResponse {
    thread: Thread,
    messages: Vec<MessageRowView>,
    bodies: Vec<MessageBody>,
    body_failures: Vec<BodyFailure>,
    summary: Option<ThreadSummaryData>,
    reader_mode: String,
    right_rail: ThreadContextView,
    total_messages: u32,
    has_earlier: bool,
    earlier_before: Option<String>,
    has_later: bool,
    later_after: Option<String>,
}

#[derive(ToSchema)]
#[allow(dead_code)]
struct ThreadContextView {
    title: String,
    items: Vec<String>,
}
