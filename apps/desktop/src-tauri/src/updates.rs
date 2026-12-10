use serde::Deserialize;
use std::process::{Command, Stdio};
use tauri::Url;

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/planetaryescape/mxr/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/planetaryescape/mxr/releases/latest";
const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/planetaryescape/mxr/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheck {
    Available(UpdateInfo),
    UpToDate(String),
    Unavailable,
}

#[derive(Deserialize)]
struct ReleasePayload {
    tag_name: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Semver {
    major: u64,
    minor: u64,
    patch: u64,
    stable: bool,
}

fn parse_semver(raw: &str) -> Option<Semver> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let (core, pre) = match trimmed.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (trimmed, None),
    };
    let core = core.split_once('+').map_or(core, |(base, _)| base);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Semver {
        major,
        minor,
        patch,
        stable: pre.is_none(),
    })
}

pub fn is_dev_version(version: &str) -> bool {
    parse_semver(version)
        .map(|ver| ver.major == 0 && ver.minor == 0 && ver.patch == 0)
        .unwrap_or(true)
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(next)) => next > cur,
        _ => false,
    }
}

fn target_arch_label() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else {
        "aarch64"
    }
}

pub fn stable_dmg_download_url() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-x86_64.dmg"
    } else {
        "https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-aarch64.dmg"
    }
}

fn valid_download_url(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    if parsed.scheme() != "https" || !parsed.as_str().starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        return None;
    }
    Some(parsed.to_string())
}

pub fn parse_release_response(current_version: &str, body: &str) -> UpdateCheck {
    parse_release_response_for_arch(current_version, body, target_arch_label())
}

fn parse_release_response_for_arch(current_version: &str, body: &str, arch: &str) -> UpdateCheck {
    let Ok(payload) = serde_json::from_str::<ReleasePayload>(body) else {
        return UpdateCheck::Unavailable;
    };
    let latest_version = payload.tag_name.trim().trim_start_matches('v').to_string();
    if parse_semver(&latest_version).is_none() {
        return UpdateCheck::Unavailable;
    }
    if !is_newer(current_version, &latest_version) {
        return UpdateCheck::UpToDate(current_version.trim_start_matches('v').to_string());
    }
    let stable_name = format!("mxr-desktop-{arch}.dmg");
    let suffix = format!("-{arch}.dmg");
    let Some(download_url) = payload
        .assets
        .iter()
        .find(|asset| asset.name == stable_name)
        .or_else(|| {
            payload.assets.iter().find(|asset| {
                asset.name.starts_with("mxr-desktop-") && asset.name.ends_with(&suffix)
            })
        })
        .and_then(|asset| valid_download_url(&asset.browser_download_url))
    else {
        return UpdateCheck::Unavailable;
    };
    UpdateCheck::Available(UpdateInfo {
        latest_version,
        download_url,
    })
}

pub fn check_latest_release(current_version: &str) -> UpdateCheck {
    let curl = if cfg!(target_os = "macos") {
        "/usr/bin/curl"
    } else {
        "curl"
    };
    let user_agent = format!("mxr-desktop/{current_version}");
    let output = Command::new(curl)
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: {user_agent}"),
            LATEST_RELEASE_API,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return UpdateCheck::Unavailable;
    };
    if !output.status.success() {
        return UpdateCheck::Unavailable;
    }
    let Ok(body) = String::from_utf8(output.stdout) else {
        return UpdateCheck::Unavailable;
    };
    parse_release_response(current_version, &body)
}

pub fn banner_script(
    allowed_origin: &str,
    message: &str,
    action_label: Option<&str>,
    action_url: Option<&str>,
    auto_dismiss_ms: Option<u64>,
) -> Option<String> {
    let validated_url = match action_url {
        Some(url) if url == crate::navigation::RESTART_ACTION_URL => Some(url.to_string()),
        Some(url) => Some(valid_download_url(url)?),
        None => None,
    };
    let origin = serde_json::to_string(allowed_origin).ok()?;
    let msg = serde_json::to_string(message).ok()?;
    let label = serde_json::to_string(&action_label).ok()?;
    let url = serde_json::to_string(&validated_url).ok()?;
    let dismiss = serde_json::to_string(&auto_dismiss_ms).ok()?;
    Some(format!(
        "(function(o,m,l,u,d){{\
         if(location.origin!==o)return;\
         var id='mxr-desktop-update-bar';\
         var prev=document.getElementById(id);\
         if(prev)prev.remove();\
         var bar=document.createElement('div');\
         bar.id=id;\
         bar.setAttribute('role','status');\
         bar.style.cssText='position:fixed;right:16px;bottom:16px;z-index:2147483647;display:flex;align-items:center;gap:12px;background:#161f29;color:#e3e9f0;border:1px solid #2b3743;border-radius:6px;padding:10px 14px;font:13px/1.4 ui-sans-serif,system-ui,-apple-system,sans-serif;box-shadow:0 8px 24px rgba(0,0,0,0.4);max-width:440px;';\
         var text=document.createElement('span');\
         text.textContent=m;\
         bar.appendChild(text);\
         if(l&&u){{\
           var a=document.createElement('a');\
           a.href=u;\
           a.textContent=l;\
           a.style.cssText='background:#5cd5fc;color:#0d161f;font-weight:600;text-decoration:none;padding:4px 10px;border-radius:4px;white-space:nowrap;';\
           bar.appendChild(a);\
         }}\
         var close=document.createElement('button');\
         close.type='button';\
         close.textContent='Dismiss';\
         close.style.cssText='background:transparent;color:#a6b2bf;border:none;cursor:pointer;font:inherit;padding:2px 4px;';\
         close.addEventListener('click',function(){{bar.remove();}});\
         bar.appendChild(close);\
         document.body.appendChild(bar);\
         if(d){{setTimeout(function(){{bar.remove();}},d);}}\
         }})({origin},{msg},{label},{url},{dismiss});"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions() {
        assert!(is_newer("0.6.294", "0.6.295"));
        assert!(is_newer("0.6.294", "v0.7.0"));
        assert!(is_newer("0.6.294-rc.1", "0.6.294"));
        assert!(!is_newer("0.6.294", "0.6.294"));
        assert!(!is_newer("0.6.295", "0.6.294"));
        assert!(!is_newer("0.6.294", "0.6.294-rc.1"));
        assert!(is_dev_version("0.0.0"));
        assert!(is_dev_version("0.0.0-dev"));
        assert!(!is_dev_version("0.6.294"));
    }

    #[test]
    fn parses_release_payload_and_prefers_stable_dmg_asset() {
        let payload = r#"{
            "tag_name": "v0.6.295",
            "assets": [
                {
                    "name": "mxr-desktop-0.6.295-aarch64.dmg",
                    "browser_download_url": "https://github.com/planetaryescape/mxr/releases/download/v0.6.295/mxr-desktop-0.6.295-aarch64.dmg"
                },
                {
                    "name": "mxr-desktop-aarch64.dmg",
                    "browser_download_url": "https://github.com/planetaryescape/mxr/releases/download/v0.6.295/mxr-desktop-aarch64.dmg"
                }
            ]
        }"#;
        assert_eq!(
            parse_release_response_for_arch("0.6.294", payload, "aarch64"),
            UpdateCheck::Available(UpdateInfo {
                latest_version: "0.6.295".into(),
                download_url: "https://github.com/planetaryescape/mxr/releases/download/v0.6.295/mxr-desktop-aarch64.dmg".into(),
            })
        );
        assert_eq!(
            parse_release_response_for_arch("0.6.295", payload, "aarch64"),
            UpdateCheck::UpToDate("0.6.295".into())
        );
        assert!(banner_script(
            "http://127.0.0.1:42829",
            "mxr 0.6.297 is ready.",
            Some("Restart mxr"),
            Some(crate::navigation::RESTART_ACTION_URL),
            None
        )
        .is_some());
    }

    #[test]
    fn rejects_untrusted_or_missing_dmg_assets() {
        let untrusted = r#"{
            "tag_name": "v0.6.295",
            "assets": [
                {
                    "name": "mxr-desktop-aarch64.dmg",
                    "browser_download_url": "https://evil.example/mxr.dmg"
                }
            ]
        }"#;
        assert_eq!(
            parse_release_response_for_arch("0.6.294", untrusted, "aarch64"),
            UpdateCheck::Unavailable
        );
        let no_dmg = r#"{"tag_name": "v0.6.295", "assets": []}"#;
        assert_eq!(
            parse_release_response_for_arch("0.6.294", no_dmg, "aarch64"),
            UpdateCheck::Unavailable
        );
        assert!(valid_download_url(crate::navigation::RESTART_ACTION_URL).is_none());
        assert!(banner_script(
            "http://127.0.0.1:42829",
            "Update",
            Some("Download"),
            Some("https://evil.example/mxr.dmg"),
            None
        )
        .is_none());
    }
}
