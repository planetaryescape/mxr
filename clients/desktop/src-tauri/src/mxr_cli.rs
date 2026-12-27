use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::Url;

pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(20);
pub const BUNDLED_BINARY_NAME: &str = "mxr-engine";
pub const MXR_BIN_ENV: &str = "MXR_BIN";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum LaunchError {
    Missing,
    Failed,
    TimedOut,
}

impl LaunchError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Failed => "failed",
            Self::TimedOut => "timeout",
        }
    }
}

pub fn candidate_dirs(path_env: Option<OsString>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_env
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        dirs.push(home.join(".cargo/bin"));
        dirs.push(home.join(".local/bin"));
    }
    dirs
}

pub fn find_mxr(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("mxr"))
        .find(|path| is_executable_file(path))
}

pub fn find_bundled_mxr(current_exe: Option<&Path>) -> Option<PathBuf> {
    let dir = current_exe?.parent()?;
    if !dir.is_absolute() {
        return None;
    }
    let candidate = dir.join(BUNDLED_BINARY_NAME);
    is_executable_file(&candidate).then_some(candidate)
}

pub fn resolve_mxr(
    mxr_bin_env: Option<OsString>,
    current_exe: Option<&Path>,
    path_env: Option<OsString>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(explicit) = mxr_bin_env.filter(|value| !value.is_empty()) {
        let candidate = PathBuf::from(explicit);
        if candidate.is_absolute() && is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    if let Some(bundled) = find_bundled_mxr(current_exe) {
        return Some(bundled);
    }
    let dirs = candidate_dirs(path_env, home);
    find_mxr(&dirs)
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[derive(PartialEq, Eq)]
pub struct LaunchTarget {
    pub url: Url,
    pub browser_code: Option<String>,
}

impl std::fmt::Debug for LaunchTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchTarget")
            .field("url", &self.url)
            .field("has_browser_code", &self.browser_code.is_some())
            .finish()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchResponse {
    url: String,
    #[serde(default)]
    browser_code: Option<String>,
}

pub fn parse_launch_target(stdout: &str) -> Option<LaunchTarget> {
    let line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let response: LaunchResponse = serde_json::from_str(line).ok()?;
    let mut url = Url::parse(&response.url).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let is_localhost_alias = host == "mxr.localhost" || host.ends_with(".localhost");
    let loopback =
        host == "localhost" || is_localhost_alias || host == "127.0.0.1" || host == "[::1]";
    let valid = match (url.scheme(), response.browser_code.as_deref()) {
        ("http", None) => loopback,
        ("https", Some(code)) => valid_browser_code(code),
        _ => false,
    };
    if !valid {
        return None;
    }
    if url.scheme() == "http" && is_localhost_alias {
        url.set_host(Some("127.0.0.1")).ok()?;
    }
    Some(LaunchTarget {
        url,
        browser_code: response.browser_code,
    })
}

pub(super) fn valid_browser_code(code: &str) -> bool {
    code.len() == 64
        && code
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn locate() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let current_exe = std::env::current_exe().ok();
    resolve_mxr(
        std::env::var_os(MXR_BIN_ENV),
        current_exe.as_deref(),
        std::env::var_os("PATH"),
        home.as_deref(),
    )
}

pub fn launch(timeout: Duration) -> Result<LaunchTarget, LaunchError> {
    run_web(&locate().ok_or(LaunchError::Missing)?, timeout)
}

pub fn waiting_count() -> Option<u32> {
    parse_waiting_count(&read_json(
        &locate()?,
        &["modes", "rail", "--format", "json"],
        READ_TIMEOUT,
    )?)
}

pub fn web_keys() -> Option<Vec<KeyRow>> {
    let rows = read_json(
        &locate()?,
        &["keys", "--client", "web", "--format", "json"],
        READ_TIMEOUT,
    )?;
    serde_json::from_str(&rows).ok()
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct KeyRow {
    pub action: String,
    pub key: String,
    #[serde(default)]
    pub mac_only: bool,
    #[serde(default)]
    pub off: bool,
}

#[derive(serde::Deserialize)]
struct Rail {
    entries: Vec<RailEntry>,
}

#[derive(serde::Deserialize)]
struct RailEntry {
    id: String,
    #[serde(default)]
    badge: Option<u32>,
}

fn parse_waiting_count(rail: &str) -> Option<u32> {
    let rail: Rail = serde_json::from_str(rail).ok()?;
    rail.entries
        .into_iter()
        .find(|entry| entry.id == "now")
        .map(|entry| entry.badge.unwrap_or(0))
}

fn read_json(mxr: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(mxr)
        .args(args)
        .env("MXR_DAEMON_AUTOSTART", "off")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let read = stdout.read_to_string(&mut out).is_ok();
        let _ = tx.send(read.then_some(out));
    });
    let out = rx.recv_timeout(timeout).ok().flatten();
    if out.is_none() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    out.filter(|_| status.success())
}

fn run_web(mxr: &Path, timeout: Duration) -> Result<LaunchTarget, LaunchError> {
    let mut child = Command::new(mxr)
        .args(["web", "--session-json", "--no-open"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| LaunchError::Failed)?;
    let stdout = child.stdout.take().ok_or(LaunchError::Failed)?;

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let mut reader = BufReader::new(stdout.take(4097));
        let _ = reader.read_line(&mut out);
        let _ = tx.send((out.len() <= 4096).then_some(out));
    });

    let deadline = Instant::now() + timeout;
    let remaining = |now: Instant| deadline.saturating_duration_since(now);
    let Ok(out) = rx.recv_timeout(remaining(Instant::now())) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(LaunchError::TimedOut);
    };

    let Some(out) = out else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(LaunchError::Failed);
    };

    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return Err(LaunchError::Failed),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(LaunchError::TimedOut);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    parse_launch_target(&out).ok_or(LaunchError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn parses_the_default_bridge_url() {
        let target = parse_launch_target(r#"{"url":"http://mxr.localhost:42829"}"#).unwrap();
        let url = target.url;
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(url.port(), Some(42829));
    }

    #[test]
    fn the_count_is_the_badge_on_now() {
        let rail = r#"{"generated_at":"2026-12-24T00:00:00Z","entries":[
            {"id":"now","name":"Now","count":5,"badge":5},
            {"id":"messages","name":"Messages","count":4},
            {"id":"todo","name":"Todos","count":1}],"more":[]}"#;
        assert_eq!(parse_waiting_count(rail), Some(5));
        assert_eq!(
            parse_waiting_count(r#"{"entries":[{"id":"now"}]}"#),
            Some(0)
        );
        assert_eq!(parse_waiting_count(r#"{"entries":[]}"#), None);
        assert_eq!(parse_waiting_count("mxr is not running"), None);
    }

    #[test]
    fn a_read_never_starts_mxr_and_reports_failure() {
        let mxr = script(
            &tempdir("read"),
            "mxr",
            "#!/bin/sh\necho \"$MXR_DAEMON_AUTOSTART $1\"\nexit \"$2\"\n",
            0o755,
        );
        let read = |code| read_json(&mxr, &["rail", code], Duration::from_secs(20));
        assert_eq!(read("0").as_deref(), Some("off rail\n"));
        assert_eq!(read("1"), None);
    }

    #[test]
    fn takes_the_first_non_empty_line() {
        let url = parse_launch_target("\n  {\"url\":\"http://127.0.0.1:5000\"}  \nnoise\n")
            .unwrap()
            .url;
        assert_eq!(url.port(), Some(5000));
    }

    #[test]
    fn rejects_urls_that_are_not_a_local_bridge() {
        for bad in [
            "",
            "not a url",
            "https://mxr.localhost:1",
            "http://example.com:42829",
            "http://localhost.evil.com",
            "http://user:pw@127.0.0.1:1",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            let output = serde_json::json!({"url": bad}).to_string();
            assert!(parse_launch_target(&output).is_none(), "{bad}");
        }
    }

    #[test]
    fn accepts_an_https_host_only_with_a_browser_code_and_redacts_debug() {
        let code = "b".repeat(64);
        let output =
            serde_json::json!({"url":"https://mail.example.test", "browser_code":code}).to_string();
        let target = parse_launch_target(&output).unwrap();
        assert_eq!(target.url.as_str(), "https://mail.example.test/");
        assert_eq!(target.browser_code.as_deref(), Some(code.as_str()));
        assert!(!format!("{target:?}").contains(&code));
    }

    #[test]
    fn refuses_launch_credentials_in_urls_and_insecure_remote_codes() {
        let code = "c".repeat(64);
        for url in [
            "http://mail.example.test/",
            "http://mxr.localhost:42829/",
            "https://user:pass@mail.example.test/",
            "https://mail.example.test/#code=secret",
            "https://mail.example.test/?code=secret",
            "https://mail.example.test/elsewhere",
            "file:///tmp/mxr",
        ] {
            let output = serde_json::json!({"url":url, "browser_code":code}).to_string();
            assert!(parse_launch_target(&output).is_none(), "{url}");
        }
        for code in ["c".repeat(63), "C".repeat(64), "g".repeat(64)] {
            let output =
                serde_json::json!({"url":"https://mail.example.test/", "browser_code":code})
                    .to_string();
            assert!(parse_launch_target(&output).is_none());
        }
        assert!(parse_launch_target(r#"{"url":"https://mail.example.test/"}"#).is_none());
        assert!(
            parse_launch_target(r#"{"url":"http://mxr.localhost:42829/","unexpected":true}"#)
                .is_none()
        );
    }

    #[test]
    fn path_entries_come_before_fallbacks() {
        let dirs = candidate_dirs(
            Some(OsString::from("/custom/bin:/usr/bin")),
            Some(Path::new("/Users/me")),
        );
        assert_eq!(dirs[0], PathBuf::from("/custom/bin"));
        assert_eq!(dirs[1], PathBuf::from("/usr/bin"));
        for expected in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Users/me/.cargo/bin",
            "/Users/me/.local/bin",
        ] {
            assert!(dirs.contains(&PathBuf::from(expected)), "{expected}");
        }
    }

    #[test]
    fn works_without_a_path_or_home() {
        let dirs = candidate_dirs(None, None);
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/usr/local/bin")
            ]
        );
    }

    fn script(dir: &Path, name: &str, body: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn find_mxr_skips_non_executable_and_relative_entries() {
        let tmp = tempdir("find");
        let plain = tmp.join("plain");
        let good = tmp.join("good");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(&good).unwrap();
        script(&plain, "mxr", "", 0o644);
        let exe = script(&good, "mxr", "", 0o755);
        let dirs = vec![PathBuf::from("relative"), plain, good];
        assert_eq!(find_mxr(&dirs), Some(exe));
        assert_eq!(find_mxr(&[]), None);
    }

    #[test]
    fn run_web_returns_the_printed_url() {
        let tmp = tempdir("ok");
        let mxr = script(
            &tmp,
            "mxr",
            "#!/bin/sh\nprintf '%s\\n' '{\"url\":\"http://mxr.localhost:4242\"}'\n",
            0o755,
        );
        let url = run_web(&mxr, Duration::from_secs(5)).unwrap();
        assert_eq!(url.url.port(), Some(4242));
    }

    #[test]
    fn run_web_requests_the_session_contract_and_keeps_the_code_out_of_the_url() {
        let tmp = tempdir("remote");
        let code = "e".repeat(64);
        let response =
            serde_json::json!({"url":"https://mail.example.test/","browser_code":code}).to_string();
        let mxr = script(&tmp, "mxr", &format!("#!/bin/sh\n[ \"$*\" = \"web --session-json --no-open\" ] || exit 2\nprintf '%s\\n' '{response}'\n"), 0o755);
        let target = run_web(&mxr, Duration::from_secs(5)).unwrap();
        assert_eq!(target.url.as_str(), "https://mail.example.test/");
        assert_eq!(target.browser_code.as_deref(), Some(code.as_str()));
    }

    #[test]
    fn run_web_reports_failure_and_bad_output() {
        let tmp = tempdir("fail");
        let fails = script(
            &tmp,
            "fails",
            "#!/bin/sh\necho http://localhost:1\nexit 3\n",
            0o755,
        );
        assert_eq!(
            run_web(&fails, Duration::from_secs(5)),
            Err(LaunchError::Failed)
        );
        let junk = script(&tmp, "junk", "#!/bin/sh\necho hello\n", 0o755);
        assert_eq!(
            run_web(&junk, Duration::from_secs(5)),
            Err(LaunchError::Failed)
        );
    }

    #[test]
    fn run_web_times_out_and_kills_the_child() {
        let tmp = tempdir("slow");
        let slow = script(&tmp, "slow", "#!/bin/sh\nsleep 30\n", 0o755);
        let started = Instant::now();
        assert_eq!(
            run_web(&slow, Duration::from_millis(300)),
            Err(LaunchError::TimedOut)
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn resolve_mxr_prefers_env_then_bundled_sidecar_then_path() {
        let tmp = tempdir("resolve");
        let app_dir = tmp.join("MacOS");
        let path_dir = tmp.join("bin");
        let env_dir = tmp.join("custom");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&path_dir).unwrap();
        std::fs::create_dir_all(&env_dir).unwrap();

        let current_exe = script(&app_dir, "mxr", "", 0o755);
        let path_mxr = script(&path_dir, "mxr", "", 0o755);
        let env_mxr = script(&env_dir, "mxr-dev", "", 0o755);

        assert_eq!(
            resolve_mxr(
                None,
                Some(&current_exe),
                Some(path_dir.as_os_str().to_os_string()),
                None
            ),
            Some(path_mxr.clone())
        );

        let bundled = script(&app_dir, BUNDLED_BINARY_NAME, "", 0o755);
        assert_eq!(
            resolve_mxr(
                None,
                Some(&current_exe),
                Some(path_dir.as_os_str().to_os_string()),
                None
            ),
            Some(bundled)
        );

        assert_eq!(
            resolve_mxr(
                Some(env_mxr.as_os_str().to_os_string()),
                Some(&current_exe),
                Some(path_dir.as_os_str().to_os_string()),
                None
            ),
            Some(env_mxr)
        );
    }

    fn tempdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mxr-desktop-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
