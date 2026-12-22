#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "unit tests use panic and unwrap to keep fixture failures direct"
    )
)]

mod account_workflow;
mod accounts_helpers;
pub mod action;
pub mod app;
mod assistant_ipc;
mod async_result;
pub mod client;
mod compose_flow;
mod compose_persistence;
mod daemon_events;
mod deferred_html;
mod editor;
mod export_output;
pub use export_output::copy_to_clipboard;
pub mod input;
mod ipc;
pub mod keybindings;
mod keymap_names;
mod local_io;
pub mod local_state;
mod runner;
mod runtime;
mod search_ipc;
mod send_recovery;
mod send_recovery_state;
pub mod terminal_images;
mod terminal_session;
#[cfg(test)]
mod test_fixtures;
pub mod theme;
pub mod thread_context_rows;
pub mod ui;

pub(crate) use async_result::AsyncResult;
pub use runner::run;

pub fn html_jobs() -> Vec<&'static dyn mxr_html_worker::AnyJob> {
    ui::rich_html::html_jobs()
}

pub(crate) const REGEX_DFA_SIZE_LIMIT: usize = 16 * 1024;

pub(crate) fn bounded_regex(pattern: &str) -> regex::Regex {
    regex::RegexBuilder::new(pattern)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
        .expect("static regex pattern must compile")
}

#[cfg(test)]
mod connection_state_tests;
