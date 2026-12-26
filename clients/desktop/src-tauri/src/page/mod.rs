use crate::navigation::{is_app_origin, DOWN_PAGE};
use serde::Serialize;
use serde_json::json;
use std::hash::{BuildHasher, Hasher, RandomState};
use tauri::Url;

const BRIDGE: &str = include_str!("bridge.js");

pub const OVERLAY_PROBE: &str = "getComputedStyle(document.documentElement)\
     .getPropertyValue('--desktop-titlebar').trim()==='overlay'";

pub const UNSAVED_PROBE: &str = "(function(){\
     var event=new Event('beforeunload',{cancelable:true});\
     window.dispatchEvent(event);\
     return event.defaultPrevented;})()";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageCommand {
    Drag,
    TitleBarDoubleClick,
    BannerAction,
    BannerClosed,
    RefreshBadge,
    GetShortcut {
        request: String,
    },
    SetShortcut {
        request: String,
        keys: Option<String>,
    },
    StartEngine {
        request: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BannerAction {
    Restart,
    Open(Url),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub message: String,
    pub action: Option<(String, BannerAction)>,
    pub close: &'static str,
    pub closes_after_ms: Option<u64>,
}

impl Banner {
    pub fn note(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            action: None,
            close: "Dismiss",
            closes_after_ms: None,
        }
    }

    pub fn brief(message: impl Into<String>) -> Self {
        Self {
            closes_after_ms: Some(5000),
            ..Self::note(message)
        }
    }

    pub fn restart(message: impl Into<String>) -> Self {
        Self {
            action: Some(("Restart now".into(), BannerAction::Restart)),
            close: "Later",
            ..Self::note(message)
        }
    }

    pub fn open(message: impl Into<String>, label: &str, url: Url) -> Self {
        Self {
            action: Some((label.into(), BannerAction::Open(url))),
            ..Self::note(message)
        }
    }
}

pub struct PageChannel {
    token: String,
}

impl Default for PageChannel {
    fn default() -> Self {
        let part = || RandomState::new().build_hasher().finish();
        Self {
            token: format!("mxr{:016x}{:016x}", part(), part()),
        }
    }
}

impl PageChannel {
    pub fn initialization_script(&self, version: &str) -> String {
        let config = json!({
            "token": self.token,
            "base": if cfg!(target_os = "windows") {
                "http://tauri.localhost/down.html"
            } else {
                DOWN_PAGE
            },
            "platform": std::env::consts::OS,
            "version": version,
        });
        format!("{BRIDGE}({config});")
    }

    pub fn parse(&self, url: &Url) -> Option<PageCommand> {
        let value = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        if !is_app_origin(url) || value("token")? != self.token {
            return None;
        }
        match value("desktop")?.as_str() {
            "drag" => Some(PageCommand::Drag),
            "title-bar-double-click" => Some(PageCommand::TitleBarDoubleClick),
            "banner-action" => Some(PageCommand::BannerAction),
            "banner-closed" => Some(PageCommand::BannerClosed),
            "refresh-badge" => Some(PageCommand::RefreshBadge),
            "get-shortcut" => Some(PageCommand::GetShortcut {
                request: value("request")?,
            }),
            "set-shortcut" => Some(PageCommand::SetShortcut {
                request: value("request")?,
                keys: value("keys"),
            }),
            "start-mxr" => Some(PageCommand::StartEngine {
                request: value("request")?,
            }),
            _ => None,
        }
    }

    fn event_script(&self, detail: serde_json::Value) -> String {
        format!(
            "window.dispatchEvent(new CustomEvent({},{{detail:{detail}}}));",
            json!(self.token)
        )
    }

    pub fn banner_script(&self, banner: &Banner) -> String {
        self.event_script(json!({
            "type": "banner",
            "message": banner.message,
            "action": banner.action.as_ref().map(|(label, _)| json!({ "label": label })),
            "close": banner.close,
            "closesAfterMs": banner.closes_after_ms,
        }))
    }

    pub fn full_screen_script(&self, on: bool) -> String {
        self.event_script(json!({ "type": "full-screen", "on": on }))
    }

    pub fn zoom_script(&self, scale: f64) -> String {
        self.event_script(json!({ "type": "zoom", "scale": scale }))
    }

    pub fn no_overlay_script(&self) -> String {
        self.event_script(json!({ "type": "no-overlay" }))
    }

    pub fn reply_script(&self, request: &str, result: &impl Serialize) -> String {
        self.event_script(json!({ "type": "reply", "request": request, "result": result }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(channel: &PageChannel, query: &str) -> Option<PageCommand> {
        channel.parse(&Url::parse(&format!("{DOWN_PAGE}?{query}")).unwrap())
    }

    #[test]
    fn a_command_needs_the_token_that_only_the_page_script_holds() {
        let channel = PageChannel::default();
        let token = &channel.token;
        assert_eq!(
            command(&channel, &format!("desktop=drag&token={token}")),
            Some(PageCommand::Drag)
        );
        for query in [
            "desktop=banner-action".to_string(),
            "desktop=banner-action&token=".to_string(),
            "desktop=banner-action&token=mxr0".to_string(),
            format!("desktop=banner-action&token=wrong&token={token}"),
            format!("desktop=unknown&token={token}"),
        ] {
            assert_eq!(command(&channel, &query), None, "{query}");
        }
        assert_ne!(PageChannel::default().token, *token);
    }

    #[test]
    fn a_shortcut_change_carries_its_keys_and_the_request_to_answer() {
        let channel = PageChannel::default();
        let token = &channel.token;
        assert_eq!(
            command(
                &channel,
                &format!("request=4&keys=Super%2BShift%2BKeyM&desktop=set-shortcut&token={token}")
            ),
            Some(PageCommand::SetShortcut {
                request: "4".into(),
                keys: Some("Super+Shift+KeyM".into()),
            })
        );
        assert_eq!(
            command(
                &channel,
                &format!("request=5&desktop=set-shortcut&token={token}")
            ),
            Some(PageCommand::SetShortcut {
                request: "5".into(),
                keys: None,
            })
        );
        assert_eq!(
            command(&channel, &format!("desktop=set-shortcut&token={token}")),
            None
        );
    }

    #[test]
    fn a_start_takes_only_the_request_to_answer() {
        let channel = PageChannel::default();
        let token = &channel.token;
        assert_eq!(
            command(
                &channel,
                &format!("request=7&command=rm&url=http%3A%2F%2Fevil.test&desktop=start-mxr&token={token}")
            ),
            Some(PageCommand::StartEngine {
                request: "7".into()
            })
        );
        assert_eq!(command(&channel, "request=7&desktop=start-mxr"), None);
    }

    #[test]
    fn text_sent_to_the_page_stays_text() {
        let script = PageChannel::default()
            .banner_script(&Banner::note("\"});alert(1);//</script>\u{2028}"));
        assert!(script.contains(r#"\"});alert(1);//"#));
        assert_eq!(script.matches("dispatchEvent").count(), 1);
    }
}
