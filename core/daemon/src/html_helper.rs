//! The HTML helper: untrusted mail HTML is parsed in a child process.
//!
//! The helper is this same executable started as `mxr __html-worker`. Every
//! process that parses mail HTML (the daemon, the TUI, the CLI) installs a
//! supervisor in `main`; the child starts on the first parse and is restarted
//! if it times out or dies. See `mxr_html_worker` for the mechanics and
//! blueprint chapter 7 for why.

use std::process::ExitCode;

use mxr_html_worker::AnyJob;

pub use mxr_html_worker::{install_for_current_executable as install, HELPER_ARG};

pub fn jobs() -> Vec<&'static dyn AnyJob> {
    let mut jobs = mxr_reader::html_jobs();
    jobs.extend(mxr_reading::html_jobs());
    jobs.extend(mxr_safety::gaps::html_jobs());
    jobs.extend(mxr_outbound::html::html_jobs());
    jobs.extend(mxr_tui::html_jobs());
    jobs.extend(crate::handler::html_jobs());
    jobs
}

pub fn run_helper() -> ExitCode {
    mxr_html_worker::run_helper(&jobs())
}

pub fn stats() -> mxr_protocol::HtmlHelperStats {
    let stats = mxr_html_worker::stats();
    mxr_protocol::HtmlHelperStats {
        installed: stats.installed,
        requests: stats.requests,
        restarts: stats.restarts,
        timeouts: stats.timeouts,
        deaths: stats.deaths,
        job_errors: stats.job_errors,
        fallbacks: stats.fallbacks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_parse_the_workspace_isolates_is_registered() {
        let kinds: HashSet<&str> = jobs().iter().map(|job| job.kind()).collect();
        for expected in [
            "reader.render",
            "reader.split_quote",
            "reading.walk_html",
            "reading.article",
            "reading.issue_reader_html",
            "safety.html_views",
            "outbound.validate_html",
            "outbound.sanitize_forwarded_html",
            "outbound.text_alternative",
            "tui.rich_lines",
            "daemon.cid_references",
            "daemon.image_sources",
        ] {
            assert!(kinds.contains(expected), "{expected} is not registered");
        }
    }
}
