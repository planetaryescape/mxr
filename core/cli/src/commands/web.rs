use crate::cli::WebAction;
use crate::platform::{default_process_control, ProcessControl};
use mxr_web::{bind_listener, WebServerConfig};
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Args {
    pub action: Option<WebAction>,
    pub host: String,
    pub port: u16,
    pub print_url: bool,
    pub session_json: bool,
    pub no_open: bool,
    pub auto_port: bool,
    pub strict_port: bool,
    pub foreground: bool,
    pub detached_child: bool,
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    if args.detached_child && !args.foreground {
        anyhow::bail!("internal error: --detached-child requires --foreground");
    }

    if let Some(action) = args.action {
        return match action {
            WebAction::Key => {
                println!("{}", load_auth_token()?);
                Ok(())
            }
            WebAction::Stop => stop_local().await,
        };
    }

    if crate::server::selected_daemon_target()?.is_paired_remote() {
        if args.foreground || args.detached_child {
            anyhow::bail!("--foreground requires the local bridge");
        }
        return run_selected_remote(&args).await;
    }

    if args.foreground {
        run_local_foreground(args).await
    } else {
        run_local_detached(args).await
    }
}

async fn run_local_detached(args: Args) -> anyhow::Result<()> {
    let host = parse_host(&args.host)?;
    validate_local_bind_host(host)?;
    let fallback_host = display_host(host);
    let current_build_id = current_bridge_build_id();

    if let Some(pid) = live_web_pid() {
        let recorded_build_id = read_web_build_id();
        if should_restart_stale_detached_bridge(recorded_build_id.as_deref(), &current_build_id) {
            eprintln!("mxr web bridge pid {pid} is running an older build; restarting it");
            let stale_port = read_web_port();
            terminate_web_pid(pid).await?;
            clear_web_state();
            if stale_port.is_some() && mxr_config::read_bridge_port() == stale_port {
                mxr_config::clear_bridge_port();
            }
        }
    }

    if let Some((host, port)) = existing_bridge(host, &fallback_host, args.port).await {
        let (bridge_url, display_url) = local_bridge_url(&host, port)?;
        present_local_launch(&bridge_url, &display_url, &args);
        return Ok(());
    }

    if let Some(pid) = live_web_pid() {
        if let Some(port) = read_web_port() {
            let recorded_host = read_web_host();
            let probe_host = recorded_host
                .as_deref()
                .map_or_else(|| host.to_string(), probe_connect_host);
            let auth_token = load_auth_token().ok();
            let verified = match auth_token.as_deref() {
                Some(token) => {
                    probe_verified_bridge(&probe_host, port, token, &current_build_id).await
                }
                None => false,
            };
            if verified {
                let host = recorded_host.unwrap_or(fallback_host);
                let (bridge_url, display_url) = local_bridge_url(&host, port)?;
                present_local_launch(&bridge_url, &display_url, &args);
                return Ok(());
            }
        }

        eprintln!("mxr web bridge pid {pid} is unresponsive or unverified; restarting it");
        let stale_port = read_web_port();
        terminate_web_pid(pid).await?;
        clear_web_state();
        if stale_port.is_some() && mxr_config::read_bridge_port() == stale_port {
            mxr_config::clear_bridge_port();
        }
    }

    clear_web_state();
    let child = spawn_detached_web_child(&args)?;
    let (host, port) = wait_for_detached_web_ready(child, host, &fallback_host, args.port).await?;
    let (bridge_url, display_url) = local_bridge_url(&host, port)?;
    present_local_launch(&bridge_url, &display_url, &args);
    Ok(())
}

async fn run_local_foreground(args: Args) -> anyhow::Result<()> {
    let host = parse_host(&args.host)?;
    validate_local_bind_host(host)?;

    let listener = bind_listener(host, args.port, should_retry_port(&args))
        .await
        .map_err(|error| {
            anyhow::anyhow!(bind_error_message(
                &args.host,
                args.port,
                args.auto_port,
                &error
            ))
        })?;
    let addr = listener.local_addr()?;
    if addr.port() != args.port {
        eprintln!(
            "configured port {} was in use; bound {} instead",
            args.port,
            addr.port()
        );
    }
    if let Err(err) = mxr_config::write_bridge_port(addr.port()) {
        eprintln!("warning: could not write bridge-port file ({err})");
    }

    let auth_token = load_auth_token()?;

    let bridge_cfg = mxr_config::load_config()
        .map(|c| c.bridge)
        .unwrap_or_default();
    let config = WebServerConfig::new(
        crate::server::resolve_daemon_socket_unix_only()?,
        auth_token.clone(),
    )
    .with_cors_allowlist(bridge_cfg.cors_allowlist.clone())
    .with_host_allowlist(bridge_cfg.host_allowlist.clone())
    .with_auto_local_token(bridge_cfg.auto_local_token);

    let display_host = display_host(addr.ip());
    if args.detached_child {
        write_web_state(&display_host, addr.port())?;
    }
    let bridge_url = format!("http://{display_host}:{}", addr.port());

    if args.print_url {
        println!("{bridge_url}");
        eprintln!(
            "mxr web bridge listening on http://{display_host}:{}",
            addr.port()
        );
    } else {
        eprintln!(
            "mxr web bridge listening on http://{display_host}:{} (token cached at {})",
            addr.port(),
            mxr_config::bridge_token_path().display()
        );
        if !args.no_open {
            let url = bridge_url.clone();
            tokio::spawn(async move {
                if let Err(error) = open::that(&url) {
                    eprintln!("failed to open browser: {error}; visit {url} manually");
                }
            });
            print_install_tip(args.print_url, args.no_open);
        } else {
            println!("{bridge_url}");
        }
    }

    mxr_web::serve(listener, config)
        .await
        .map_err(anyhow::Error::from)
}

async fn stop_local() -> anyhow::Result<()> {
    let Some(pid) = live_web_pid() else {
        clear_web_state();
        println!("mxr web bridge is not running");
        return Ok(());
    };

    terminate_web_pid(pid).await?;
    clear_web_state();
    println!("stopped mxr web bridge (pid {pid})");
    Ok(())
}

async fn run_selected_remote(args: &Args) -> anyhow::Result<()> {
    let state = mxr_config::connection_state::read(&mxr_config::connection_state::path())?;
    let saved = state
        .selected
        .ok_or_else(|| anyhow::anyhow!("Saved remote selection changed; retry mxr web"))?;
    let _connection =
        mxr_sdk::selected_daemon::connect_registration(&saved, mxr_protocol::ClientKind::Web)
            .await?;
    let data = mxr_sdk::remote_connection::authority(
        &saved.origin,
        "browser-grants",
        mxr_protocol::RemoteRequest::IssueBrowserCode {
            client_id: saved.client_id.clone(),
            mail_secret: saved.mail_secret.clone(),
        },
    )
    .await?;
    let mxr_protocol::ResponseData::RemoteAuthority {
        response: mxr_protocol::RemoteResponse::BrowserCode { code, .. },
    } = data
    else {
        anyhow::bail!(
            "Host did not issue a browser code; upgrade host and clients to matching mxr versions"
        );
    };
    let current = mxr_config::connection_state::read(&mxr_config::connection_state::path())?;
    if current.generation != state.generation {
        anyhow::bail!("Saved selection changed during launch; retry mxr web");
    }
    if args.session_json {
        println!(
            "{}",
            serde_json::json!({"url": saved.origin, "browser_code":code.expose()})
        );
    } else {
        eprintln!(
            "Opening the mxr sign-in form. Enter this single-use code in the browser (expires in two minutes):\n{}",
            code.expose()
        );
        let launch = format!("{}/api/v1/remote/browser-launch", saved.origin);
        present_launch_url(&launch, &launch, args.print_url, args.no_open);
    }
    Ok(())
}

fn present_local_launch(url: &str, display: &str, args: &Args) {
    if args.session_json {
        println!("{}", serde_json::json!({"url":url}));
    } else {
        present_launch_url(url, display, args.print_url, args.no_open);
    }
}

fn parse_host(host: &str) -> anyhow::Result<IpAddr> {
    host.parse()
        .map_err(|error| anyhow::anyhow!("invalid host `{host}`: {error}"))
}

fn validate_local_bind_host(host: IpAddr) -> anyhow::Result<()> {
    if host.is_loopback() {
        Ok(())
    } else {
        anyhow::bail!(
            "local web bridge bind address {host} is non-loopback; public/LAN bridge serving is reserved for future TLS remote mode"
        )
    }
}

fn display_host(host: IpAddr) -> String {
    match host {
        IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST => "mxr.localhost".to_string(),
        IpAddr::V4(ip) if ip.is_unspecified() => "127.0.0.1".to_string(),
        IpAddr::V6(ip) if ip == std::net::Ipv6Addr::LOCALHOST => "[::1]".to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
        IpAddr::V4(ip) => ip.to_string(),
    }
}

fn load_auth_token() -> anyhow::Result<String> {
    if let Ok(value) = std::env::var("MXR_WEB_BRIDGE_TOKEN") {
        if !value.trim().is_empty() {
            return Ok(value);
        }
    }
    if let Ok(config) = mxr_config::load_config() {
        if let Some(token_path) = config.bridge.token_path {
            let fs = mxr_config::default_private_fs();
            if token_path.exists() {
                fs.ensure_private_file(&token_path).map_err(|error| {
                    anyhow::anyhow!(
                        "failed to tighten permissions on configured bridge token {}: {error}",
                        token_path.display()
                    )
                })?;
                let raw = std::fs::read_to_string(&token_path).map_err(|error| {
                    anyhow::anyhow!(
                        "failed to read configured bridge token {}: {error}",
                        token_path.display()
                    )
                })?;
                let token = raw.trim();
                if !token.is_empty() {
                    return Ok(token.to_string());
                }
            }
            let generated = uuid::Uuid::new_v4().simple().to_string();
            fs.write_private_file_atomic(&token_path, format!("{generated}\n").as_bytes())
                .map_err(|error| {
                    anyhow::anyhow!(
                        "failed to write configured bridge token {}: {error}",
                        token_path.display()
                    )
                })?;
            return Ok(generated);
        }
    }
    mxr_config::read_or_create_bridge_token().map_err(|error| {
        anyhow::anyhow!(
            "failed to read or create bridge token at {}: {error}",
            mxr_config::bridge_token_path().display()
        )
    })
}

fn probe_connect_host(display: &str) -> String {
    if display == "mxr.localhost" {
        "127.0.0.1".to_string()
    } else {
        display
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string()
    }
}

fn local_bridge_url(host: &str, port: u16) -> anyhow::Result<(String, String)> {
    let display_url = format!("http://{host}:{port}");
    Ok((display_url.clone(), display_url))
}

fn should_retry_port(args: &Args) -> bool {
    args.auto_port && !args.strict_port
}

fn current_bridge_build_id() -> String {
    mxr_sdk::current_daemon_build_id()
}

fn should_restart_stale_detached_bridge(
    recorded_build_id: Option<&str>,
    current_build_id: &str,
) -> bool {
    recorded_build_id != Some(current_build_id)
}

async fn existing_bridge(
    requested_ip: IpAddr,
    fallback_host: &str,
    requested_port: u16,
) -> Option<(String, u16)> {
    let auth_token = load_auth_token().ok()?;
    let current_build_id = current_bridge_build_id();
    let requested_connect = requested_ip.to_string();
    let mut probed_cached_port = None;
    if let Some(port) = mxr_config::read_bridge_port() {
        probed_cached_port = Some(port);
        if probe_verified_bridge("127.0.0.1", port, &auth_token, &current_build_id).await {
            let host = display_host(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
            return Some((host, port));
        }
        mxr_config::clear_bridge_port();
    }

    if probed_cached_port != Some(requested_port)
        && probe_verified_bridge(
            &requested_connect,
            requested_port,
            &auth_token,
            &current_build_id,
        )
        .await
    {
        if requested_ip == IpAddr::V4(std::net::Ipv4Addr::LOCALHOST) {
            let _ = mxr_config::write_bridge_port(requested_port);
        }
        return Some((fallback_host.to_string(), requested_port));
    }

    None
}

fn bind_error_message(host: &str, port: u16, auto_port: bool, error: &std::io::Error) -> String {
    let mut message = format!("failed to bind {host}:{port}: {error}");
    if let Some(owner) = default_process_control().port_owner_description(port) {
        message.push_str(&format!("\nport {port} appears to be used by {owner}"));
    }
    if !auto_port {
        message.push_str(
            "\nmxr web uses a fixed local URL by default; stop the process using this port or pass `--auto-port` to try the next available port.",
        );
    }
    message
}

async fn probe_verified_bridge(
    host: &str,
    port: u16,
    auth_token: &str,
    expected_build_id: &str,
) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(500),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    else {
        return false;
    };
    let request = format!(
        "GET /api/v1/health?nonce={nonce} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
    );
    if tokio::time::timeout(
        Duration::from_millis(500),
        stream.write_all(request.as_bytes()),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .is_none()
    {
        return false;
    }
    let mut response = Vec::with_capacity(1024);
    let _ = tokio::time::timeout(
        Duration::from_millis(500),
        stream.take(4096).read_to_end(&mut response),
    )
    .await;
    let Ok(text) = std::str::from_utf8(&response) else {
        return false;
    };
    let Some((headers, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    if !(headers.starts_with("HTTP/1.1 200") || headers.starts_with("HTTP/1.0 200")) {
        return false;
    }
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    if payload.get("service").and_then(serde_json::Value::as_str) != Some("mxr-bridge") {
        return false;
    }
    let Some(proof) = payload.get("proof").and_then(serde_json::Value::as_str) else {
        return false;
    };
    if !mxr_web::verify_bridge_identity_proof(auth_token, &nonce, proof) {
        return false;
    }
    payload.get("build_id").and_then(serde_json::Value::as_str) == Some(expected_build_id)
}

fn present_launch_url(bridge_url: &str, display_url: &str, print_url: bool, no_open: bool) {
    if print_url || no_open {
        println!("{display_url}");
        return;
    }

    eprintln!("opening mxr web at {display_url}");
    if let Err(error) = open::that(bridge_url) {
        eprintln!("failed to open browser: {error}; visit {bridge_url} manually");
    }
    print_install_tip(print_url, no_open);
}

/// The one-line tip printed when a browser opens. Scripts read stdout, and
/// `--print-url` or `--no-open` mean nobody is watching the browser, so
/// the tip only goes out when a browser is actually opened.
fn install_tip(print_url: bool, no_open: bool) -> Option<&'static str> {
    if print_url || no_open {
        return None;
    }
    Some("tip: install it as an app (browser menu → Install mxr) for its own window and keys")
}

fn print_install_tip(print_url: bool, no_open: bool) {
    if let Some(tip) = install_tip(print_url, no_open) {
        eprintln!("{tip}");
    }
}

fn spawn_detached_web_child(args: &Args) -> anyhow::Result<std::process::Child> {
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    let stderr_path = web_child_stderr_path();
    let stderr_target = std::fs::File::options()
        .append(true)
        .create(true)
        .open(&stderr_path)
        .map_or_else(|_| std::process::Stdio::null(), std::process::Stdio::from);
    command
        .arg("web")
        .arg("--foreground")
        .arg("--detached-child")
        .arg("--no-open")
        .arg("--host")
        .arg(&args.host)
        .arg("--port")
        .arg(args.port.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(stderr_target);

    if args.strict_port {
        command.arg("--strict-port");
    }
    if args.auto_port {
        command.arg("--auto-port");
    }

    default_process_control().configure_detached(&mut command);

    command
        .spawn()
        .map_err(|error| anyhow::anyhow!("failed to start mxr web bridge: {error}"))
}

fn web_child_stderr_path() -> PathBuf {
    mxr_config::data_dir().join("logs").join("mxr-web.log")
}

/// Read the last few lines of the detached child's stderr log so a
/// startup failure can be surfaced to the user instead of swallowed as
/// a bare timeout. Returns `None` if the log is missing or empty.
fn read_recent_web_child_stderr() -> Option<String> {
    let contents = std::fs::read_to_string(web_child_stderr_path()).ok()?;
    let trimmed = contents.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let tail: Vec<&str> = trimmed.lines().rev().take(8).collect();
    if tail.is_empty() {
        None
    } else {
        Some(tail.into_iter().rev().collect::<Vec<_>>().join("\n"))
    }
}

async fn wait_for_detached_web_ready(
    mut child: std::process::Child,
    requested_ip: IpAddr,
    fallback_host: &str,
    requested_port: u16,
) -> anyhow::Result<(String, u16)> {
    let pid = child.id();
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        if read_web_pid() == Some(pid) {
            if let Some(port) = read_web_port() {
                let host = read_web_host().unwrap_or_else(|| fallback_host.to_string());
                return Ok((host, port));
            }
        }

        if !matches!(child.try_wait(), Ok(None)) {
            clear_web_state();
            if let Some(bridge) = existing_bridge(requested_ip, fallback_host, requested_port).await
            {
                return Ok(bridge);
            }
            let detail = read_recent_web_child_stderr()
                .map(|tail| format!("\nLast detached-child stderr lines:\n{tail}"))
                .unwrap_or_default();
            anyhow::bail!("mxr web bridge exited before it became ready{detail}");
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let _ = child.kill();
    let _ = child.wait();
    clear_web_state();
    let detail = read_recent_web_child_stderr()
        .map(|tail| format!("\nLast detached-child stderr lines:\n{tail}"))
        .unwrap_or_default();
    anyhow::bail!(
        "timed out waiting for mxr web bridge to start. Check `{}` for the child's logs; common cause is the bridge port being held by another process — try `mxr web --auto-port` or change `[bridge].port` in `~/.config/mxr/config.toml`.{detail}",
        web_child_stderr_path().display()
    )
}

async fn terminate_web_pid(pid: u32) -> anyhow::Result<()> {
    let control = default_process_control();
    let expected_start = control.process_start_time(pid);
    if !matches_owned_web_bridge_identity(control, pid, expected_start.as_deref()) {
        return Ok(());
    }
    control.terminate_process(pid, false)?;
    if !wait_for_process_exit(control, pid, expected_start.as_deref(), STOP_TIMEOUT).await {
        if !matches_owned_web_bridge_identity(control, pid, expected_start.as_deref()) {
            return Ok(());
        }
        control.terminate_process(pid, true)?;
        if !wait_for_process_exit(
            control,
            pid,
            expected_start.as_deref(),
            Duration::from_secs(1),
        )
        .await
        {
            anyhow::bail!("mxr web bridge pid {pid} did not exit cleanly");
        }
    }
    Ok(())
}

fn matches_owned_web_bridge_identity(
    control: &dyn ProcessControl,
    pid: u32,
    expected_start: Option<&str>,
) -> bool {
    if !process_is_owned_web_bridge(control, pid) {
        return false;
    }
    match expected_start {
        Some(expected) => control.process_start_time(pid).as_deref() == Some(expected),
        None => true,
    }
}

async fn wait_for_process_exit(
    control: &dyn ProcessControl,
    pid: u32,
    expected_start: Option<&str>,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !matches_owned_web_bridge_identity(control, pid, expected_start) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    !matches_owned_web_bridge_identity(control, pid, expected_start)
}

fn web_pid_path() -> PathBuf {
    mxr_config::data_dir().join("web.pid")
}

fn web_port_path() -> PathBuf {
    mxr_config::data_dir().join("web.port")
}

fn web_host_path() -> PathBuf {
    mxr_config::data_dir().join("web.host")
}

fn web_build_id_path() -> PathBuf {
    mxr_config::data_dir().join("web.build_id")
}

fn web_uid_path() -> PathBuf {
    mxr_config::data_dir().join("web.uid")
}

fn read_web_pid() -> Option<u32> {
    std::fs::read_to_string(web_pid_path())
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn read_web_port() -> Option<u16> {
    std::fs::read_to_string(web_port_path())
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn read_web_host() -> Option<String> {
    let host = std::fs::read_to_string(web_host_path()).ok()?;
    let host = host.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn read_web_build_id() -> Option<String> {
    let build_id = std::fs::read_to_string(web_build_id_path()).ok()?;
    let build_id = build_id.trim();
    if build_id.is_empty() {
        None
    } else {
        Some(build_id.to_string())
    }
}

fn live_web_pid() -> Option<u32> {
    let pid = read_web_pid()?;
    if process_is_owned_web_bridge(default_process_control(), pid) {
        Some(pid)
    } else {
        clear_web_state();
        None
    }
}

fn process_is_owned_web_bridge(control: &dyn ProcessControl, pid: u32) -> bool {
    if !control.process_is_alive(pid) {
        return false;
    }
    if let Some(current_uid) = control.current_user_id() {
        if control.process_owner_uid(pid) != Some(current_uid) {
            return false;
        }
    }
    let Some(command) = control.process_command(pid) else {
        return false;
    };
    command.contains(" web ") && command.contains("--detached-child")
}

fn write_web_state(host: &str, port: u16) -> std::io::Result<()> {
    let fs = mxr_config::default_private_fs();
    fs.write_private_file_atomic(&web_host_path(), format!("{host}\n").as_bytes())?;
    fs.write_private_file_atomic(&web_port_path(), format!("{port}\n").as_bytes())?;
    fs.write_private_file_atomic(
        &web_build_id_path(),
        format!("{}\n", current_bridge_build_id()).as_bytes(),
    )?;
    if let Some(uid) = default_process_control().current_user_id() {
        fs.write_private_file_atomic(&web_uid_path(), format!("{uid}\n").as_bytes())?;
    }
    fs.write_private_file_atomic(
        &web_pid_path(),
        format!("{}\n", std::process::id()).as_bytes(),
    )?;
    Ok(())
}

fn clear_web_state() {
    let _ = std::fs::remove_file(web_pid_path());
    let _ = std::fs::remove_file(web_port_path());
    let _ = std::fs::remove_file(web_host_path());
    let _ = std::fs::remove_file(web_build_id_path());
    let _ = std::fs::remove_file(web_uid_path());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn local_foreground_fails_fast_when_fixed_port_is_busy() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let temp = tempfile::TempDir::new().unwrap();
        let config_dir = temp.path().join("config");
        let data_dir = temp.path().join("data");
        let socket_path = temp.path().join("mxr.sock");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        temp_env::with_vars(
            [
                ("MXR_CONFIG_DIR", Some(config_dir)),
                ("MXR_DATA_DIR", Some(data_dir)),
                ("MXR_SOCKET_PATH", Some(socket_path)),
                ("MXR_WEB_BRIDGE_TOKEN", Some(temp.path().join("token"))),
            ],
            || {
                let result = runtime.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(2),
                        run_local_foreground(Args {
                            action: None,
                            host: "127.0.0.1".into(),
                            port,
                            print_url: false,
                            session_json: false,
                            no_open: true,
                            auto_port: false,
                            strict_port: false,
                            foreground: true,
                            detached_child: false,
                        }),
                    )
                    .await
                });

                let error = result
                    .expect("fixed-port conflict should fail, not hang")
                    .expect_err("fixed-port conflict should return an error");
                let message = error.to_string();
                assert!(message.contains(&format!("127.0.0.1:{port}")));
                assert!(message.contains("--auto-port"));
            },
        );
    }

    #[test]
    fn local_web_rejects_non_loopback_bind_hosts() {
        assert!(validate_local_bind_host(IpAddr::V4(Ipv4Addr::LOCALHOST)).is_ok());
        let error = validate_local_bind_host(IpAddr::V4(Ipv4Addr::UNSPECIFIED)).unwrap_err();
        assert!(
            error.to_string().contains("non-loopback"),
            "non-loopback bind rejection should explain the safety boundary: {error}"
        );
    }

    #[tokio::test]
    async fn bridge_health_probe_rejects_non_mxr_and_unverified_spoof_services() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0_u8; 1024];
            let _ = stream.read(&mut buf).await.unwrap();
            let body = r#"{"service":"mxr-bridge","proof":"forged"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        assert!(
            !probe_verified_bridge(
                "127.0.0.1",
                addr.port(),
                "real-secret-token",
                &current_bridge_build_id()
            )
            .await
        );
        server.await.unwrap();
    }

    #[test]
    fn stale_detached_bridge_is_marked_for_restart_on_build_mismatch() {
        let current = current_bridge_build_id();
        assert!(should_restart_stale_detached_bridge(None, &current));
        assert!(should_restart_stale_detached_bridge(
            Some("older-build-id"),
            &current
        ));
        assert!(!should_restart_stale_detached_bridge(
            Some(&current),
            &current
        ));
    }

    #[test]
    fn a_child_that_lost_the_port_to_the_daemon_bridge_hands_over_to_it() {
        let temp = tempfile::TempDir::new().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        temp_env::with_vars(
            [
                ("MXR_CONFIG_DIR", Some(temp.path().join("config"))),
                ("MXR_DATA_DIR", Some(temp.path().join("data"))),
                (
                    "MXR_WEB_BRIDGE_TOKEN",
                    Some(std::path::PathBuf::from("handover-token")),
                ),
            ],
            || {
                runtime.block_on(async {
                    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                        .await
                        .unwrap();
                    let port = listener.local_addr().unwrap().port();
                    let server = spawn_health_server(
                        listener,
                        true,
                        Some("handover-token".to_string()),
                        Some(current_bridge_build_id()),
                    );
                    let child = std::process::Command::new("true").spawn().unwrap();
                    let host = display_host(IpAddr::V4(Ipv4Addr::LOCALHOST));

                    let started = Instant::now();
                    let result = wait_for_detached_web_ready(
                        child,
                        IpAddr::V4(Ipv4Addr::LOCALHOST),
                        &host,
                        port,
                    )
                    .await;
                    assert_eq!(result.unwrap(), (host, port));
                    assert!(started.elapsed() < START_TIMEOUT);
                    server.await.unwrap();
                });
            },
        );
    }

    fn spawn_health_server(
        listener: tokio::net::TcpListener,
        mxr_bridge: bool,
        auth_token: Option<String>,
        build_id: Option<String>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};

            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0_u8; 1024];
            let read = stream.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..read]);
            let nonce = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|path| path.split_once("nonce="))
                .map(|(_, value)| value.to_string());
            let body = if mxr_bridge {
                let mut value = serde_json::json!({ "service": "mxr-bridge" });
                if let Some(build_id) = build_id {
                    value["build_id"] = serde_json::json!(build_id);
                }
                if let (Some(token), Some(nonce)) = (auth_token.as_deref(), nonce.as_deref()) {
                    value["proof"] =
                        serde_json::json!(mxr_web::bridge_identity_proof(token, nonce));
                }
                value.to_string()
            } else {
                r#"{"service":"other"}"#.to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        })
    }
}
