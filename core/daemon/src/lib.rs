#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "unit tests unwrap daemon fixtures and JSON fields for direct failures"
    )
)]

#[doc(hidden)]
pub(crate) mod account_discovery;
pub mod account_identity;
pub mod activity;
pub(crate) mod allocator;
mod assistant;
pub(crate) mod attachment_downloads;
pub mod backup;
pub(crate) mod bridge;
pub mod bug_report;
pub(crate) mod caldav;
pub(crate) mod chimes;
pub(crate) mod companion_apps;
pub(crate) mod event_changes;
#[doc(hidden)]
pub mod handler;
pub(crate) mod history_text;
pub mod html_helper;
pub(crate) mod idle_exit;
pub(crate) mod llm_background;
pub mod llm_keys;
#[cfg(feature = "langfuse")]
pub(crate) mod llm_tracing;
pub(crate) use mxr_config::logging;
pub mod loops;
pub(crate) mod message_deletion;
pub(crate) mod power;
pub(crate) mod provider_credentials;
pub mod reindex;
pub(crate) mod remote_lifecycle;
pub(crate) mod serve;
pub mod server;
pub mod snooze;
#[doc(hidden)]
pub mod state;
pub mod sync_history;
#[cfg(test)]
pub(crate) mod test_fixtures;
pub mod unsubscribe;

pub(crate) const REGEX_DFA_SIZE_LIMIT: usize = 16 * 1024;

pub(crate) fn try_bounded_regex(pattern: &str) -> Result<regex::Regex, regex::Error> {
    regex::RegexBuilder::new(pattern)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
}

pub(crate) fn bounded_regex(pattern: &str) -> regex::Regex {
    try_bounded_regex(pattern).expect("static regex pattern must compile")
}
