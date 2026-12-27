use crate::mxr_cli::{LaunchError, LaunchTarget};
use crate::window_lifecycle::restorable_bridge_url;
use serde::Serialize;
use std::sync::Mutex;
use tauri::Url;

pub const ON_ANOTHER_COMPUTER: &str = "another-computer";
pub const UNSAVED_TEXT: &str = "unsaved";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StartAnswer {
    pub problem: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AfterStart {
    Stay,
    GoTo { bridge: Url, page: Url },
    Refuse(&'static str),
}

pub fn runs_on_this_mac(bridge: &Url) -> bool {
    bridge.scheme() == "http"
}

pub fn after_start(
    launched: Result<LaunchTarget, LaunchError>,
    bridge: &Url,
    page: Option<&Url>,
) -> AfterStart {
    let target = match launched {
        Ok(target) => target,
        Err(error) => return AfterStart::Refuse(error.reason()),
    };
    if target.browser_code.is_some() {
        return AfterStart::Refuse(ON_ANOTHER_COMPUTER);
    }
    if target.url.origin() == bridge.origin() {
        return AfterStart::Stay;
    }
    let page = page
        .and_then(|page| restorable_bridge_url(page, Some(bridge)))
        .map_or_else(
            || target.url.clone(),
            |open| {
                let mut page = target.url.clone();
                page.set_path(open.path());
                page.set_query(open.query());
                page.set_fragment(open.fragment());
                page
            },
        );
    AfterStart::GoTo {
        bridge: target.url,
        page,
    }
}

#[derive(Default)]
pub struct StartRequests(Mutex<Vec<String>>);

impl StartRequests {
    pub fn join(&self, request: String) -> bool {
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        waiting.push(request);
        waiting.len() == 1
    }

    pub fn finish(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn started(url: &str) -> Result<LaunchTarget, LaunchError> {
        Ok(LaunchTarget {
            url: u(url),
            browser_code: None,
        })
    }

    #[test]
    fn the_page_stays_when_mxr_comes_back_at_the_same_address() {
        assert_eq!(
            after_start(
                started("http://127.0.0.1:42829/"),
                &u("http://127.0.0.1:42829/"),
                Some(&u("http://127.0.0.1:42829/t/thread-1?view=plain")),
            ),
            AfterStart::Stay
        );
    }

    #[test]
    fn a_new_address_opens_the_same_page_there() {
        let old = u("http://127.0.0.1:42829/");
        let go_to = |page: &str| AfterStart::GoTo {
            bridge: u("http://127.0.0.1:42830/"),
            page: u(page),
        };
        let after =
            |page: Option<&Url>| after_start(started("http://127.0.0.1:42830/"), &old, page);
        assert_eq!(
            after(Some(&u("http://127.0.0.1:42829/m/inbox?q=a%20b#row"))),
            go_to("http://127.0.0.1:42830/m/inbox?q=a%20b#row")
        );
        assert_eq!(
            after(Some(&u("https://example.com/m/inbox"))),
            go_to("http://127.0.0.1:42830/")
        );
        assert_eq!(after(None), go_to("http://127.0.0.1:42830/"));
    }

    #[test]
    fn a_failed_start_and_a_remote_mailbox_leave_the_page_alone() {
        let bridge = u("http://127.0.0.1:42829/");
        for (error, reason) in [
            (LaunchError::Missing, "missing"),
            (LaunchError::Failed, "failed"),
            (LaunchError::TimedOut, "timeout"),
        ] {
            assert_eq!(
                after_start(Err(error), &bridge, None),
                AfterStart::Refuse(reason)
            );
        }
        let remote = Ok(LaunchTarget {
            url: u("https://mail.example.test/"),
            browser_code: Some("a".repeat(64)),
        });
        assert_eq!(
            after_start(remote, &bridge, None),
            AfterStart::Refuse(ON_ANOTHER_COMPUTER)
        );
    }

    #[test]
    fn only_a_local_bridge_can_be_started_from_here() {
        assert!(runs_on_this_mac(&u("http://127.0.0.1:42829/")));
        assert!(!runs_on_this_mac(&u("https://mail.example.test/")));
    }

    #[test]
    fn requests_made_during_a_start_share_it_and_all_get_the_answer() {
        let requests = StartRequests::default();
        assert!(requests.join("1".into()));
        assert!(!requests.join("2".into()));
        assert_eq!(requests.finish(), ["1", "2"]);
        assert!(requests.join("3".into()));
    }
}
