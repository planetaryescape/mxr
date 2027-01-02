//! Preview-first host setup. Service/proxy commands never use the selected remote.
use super::{
    proxy, runner,
    state::{self, Hosting},
    supervisor,
};
use mxr_protocol::{ArchiveWorkspaceData, ClientKind, Request, ResponseData};
use std::time::Duration;

const LISTEN_PORTS: std::ops::RangeInclusive<u16> = 18741..=18760;
const FIRST_CERTIFICATE: Duration = Duration::from_secs(90);

pub(super) fn normalize_origin(origin: &str) -> anyhow::Result<String> {
    let url = url::Url::parse(origin)?;
    anyhow::ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.host_str().is_some()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "Public origin must be an HTTPS origin without credentials, path, query or fragment"
    );
    Ok(url.origin().ascii_serialization())
}

pub(super) async fn local(request: Request) -> anyhow::Result<ResponseData> {
    let mut connection =
        mxr_sdk::IpcConnection::connect_supervised(&mxr_config::socket_path(), ClientKind::Cli)
            .await?;
    match connection
        .request_response(request, |_| {}, Some(Duration::from_secs(5)))
        .await?
    {
        mxr_protocol::Response::Ok { data } => Ok(data),
        mxr_protocol::Response::Error { message, .. } => anyhow::bail!("{message}"),
    }
}
pub(super) async fn workspace() -> anyhow::Result<ArchiveWorkspaceData> {
    let status = local(Request::GetStatus).await?;
    anyhow::ensure!(
        matches!(status,ResponseData::Status{protocol_version,..} if protocol_version==mxr_protocol::IPC_PROTOCOL_VERSION),
        "mxr was updated, but the old version still runs on this computer. Restart it: mxr restart"
    );
    match local(Request::GetRecoveryStatus).await? {
        ResponseData::RecoveryStatus { recovery: status } => {
            anyhow::ensure!(
                !status.restore_pending,
                "Activate the restored workspace explicitly before hosting"
            );
            Ok(ArchiveWorkspaceData {
                workspace_id: status.workspace_id,
                recovery_generation: status.recovery_generation,
            })
        }
        _ => anyhow::bail!("Local daemon did not return workspace recovery identity"),
    }
}

pub(super) async fn prepare_foreground() -> anyhow::Result<()> {
    let identity = workspace().await?;
    if let Some(config) = state::read()? {
        anyhow::ensure!(config.daemon_enabled,"This hosted owner was stopped; explicitly start the local daemon or `serve start --confirm` before serving it");
        anyhow::ensure!(identity==config.workspace,"The local workspace changed; inspect recovery and update hosting setup before serving it");
    }
    local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::ResumeHosting,
    })
    .await?;
    Ok(())
}

pub(super) struct Plan {
    pub config: Hosting,
    pub startup: String,
    previous: Option<Hosting>,
    rendering: String,
}

impl Plan {
    pub(super) fn is_installed(&self) -> bool {
        self.previous.as_ref().is_some_and(|old| {
            old.enabled
                && old.service_installed
                && old.service_previous_digest.is_none()
                && old.service_digest.as_ref() == Some(&supervisor::digest(&self.rendering))
                && supervisor::path(&self.config).is_ok_and(|path| path.is_file())
        })
    }
}

fn free_listen_port() -> anyhow::Result<std::net::SocketAddr> {
    LISTEN_PORTS
        .map(|port| std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)))
        .find(|address| std::net::TcpListener::bind(address).is_ok())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Every local port from {} to {} is in use. Choose a free one: mxr serve setup --listen 127.0.0.1:PORT",
                LISTEN_PORTS.start(),
                LISTEN_PORTS.end()
            )
        })
}

pub(super) async fn plan(
    origin: Option<String>,
    listen: Option<std::net::SocketAddr>,
) -> anyhow::Result<Plan> {
    let previous = state::read()?;
    let listen = match (listen, &previous) {
        (Some(listen), _) => listen,
        (None, Some(old)) => old.listen,
        (None, None) => free_listen_port()?,
    };
    anyhow::ensure!(
        listen.ip() == std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST) && listen.port() != 0,
        "--listen must be 127.0.0.1 with a port, for example 127.0.0.1:18741"
    );
    let public_origin = match (origin, &previous) {
        (Some(origin), _) => normalize_origin(&origin)?,
        (None, Some(old)) => old.public_origin.clone(),
        (None, None) => proxy::free_origin().await?,
    };
    let mut config = Hosting {
        version: 1,
        executable: std::env::current_exe()?,
        config_dir: mxr_config::config_dir(),
        data_dir: mxr_config::data_dir(),
        socket: mxr_config::socket_path(),
        instance: mxr_config::app_instance_name(),
        token_dir: Some(mxr_config::token_dir()),
        secrets_file: Some(mxr_config::secrets_file_path()),
        public_origin,
        listen,
        workspace: workspace().await?,
        enabled: true,
        daemon_enabled: true,
        mapping_installed: false,
        service_installed: false,
        service_digest: None,
        service_previous_digest: None,
    };
    anyhow::ensure!(
        [
            &config.executable,
            &config.config_dir,
            &config.data_dir,
            &config.socket
        ]
        .iter()
        .all(|path| path.is_absolute())
            && config.token_dir.as_ref().is_none_or(|p| p.is_absolute())
            && config.secrets_file.as_ref().is_none_or(|p| p.is_absolute()),
        "Hosting requires absolute profile, credential and socket paths"
    );
    if let Some(old) = &previous {
        anyhow::ensure!(old.workspace==config.workspace,"The mail on this computer was replaced since sharing was set up. Check it before you share it again: https://mxr.sh/guides/hosted-mailbox-service/");
        let moves = old.public_origin != config.public_origin || old.listen != config.listen;
        anyhow::ensure!(
            !moves || (!old.enabled && !old.mapping_installed),
            "This computer already shares its mail at {}. To change that, first run mxr serve stop, then run this again. Devices that use the old address must connect again",
            old.public_origin
        );
        config.mapping_installed = old.mapping_installed;
        config.service_installed = old.service_installed;
        config.service_digest = old.service_digest.clone();
        config.service_previous_digest = old.service_previous_digest.clone();
    }
    proxy::prerequisites(&config).await?;
    let startup = supervisor::prerequisites().await?;
    let rendering = supervisor::render(&config, cfg!(target_os = "macos"))?;
    supervisor::check_install(&config, previous.as_ref())?;
    Ok(Plan {
        config,
        startup,
        previous,
        rendering,
    })
}

pub(super) async fn apply(plan: Plan, step: &dyn Fn(&str)) -> anyhow::Result<Hosting> {
    let Plan {
        mut config,
        previous,
        rendering,
        ..
    } = plan;
    let new_digest = supervisor::digest(&rendering);
    let reload_service = previous.as_ref().is_some_and(|old| {
        old.service_installed
            && (old.service_digest.as_ref() != Some(&new_digest)
                || old.service_previous_digest.is_some()
                || old.public_origin != config.public_origin
                || old.listen != config.listen)
    });
    if config.service_digest.as_ref() != Some(&new_digest) {
        config.service_previous_digest = config.service_digest.clone();
    }
    config.service_digest = Some(new_digest);
    config.service_installed = true;
    state::write(&config)?;
    if reload_service {
        if let Some(previous) = &previous {
            let _drain_guard = mxr_config::begin_hosting_drain("hosting_reload", 30)?;
            supervisor::stop(previous).await?;
        }
    }
    supervisor::install(&config, previous.as_ref())?;
    config.service_previous_digest = None;
    state::write(&config)?;
    bring_up(&mut config, step).await?;
    Ok(config)
}

async fn bring_up(config: &mut Hosting, step: &dyn Fn(&str)) -> anyhow::Result<()> {
    step("Starting the mail service");
    supervisor::start(config).await?;
    wait_local(config).await?;
    config.mapping_installed = true;
    state::write(config)?;
    step("Opening the private address. The first time can take a minute");
    proxy::publish(config).await?;
    verify_public(config).await
}

pub(super) async fn setup(
    origin: Option<String>,
    listen: Option<std::net::SocketAddr>,
    confirm: bool,
    format: crate::cli::OutputFormat,
) -> anyhow::Result<()> {
    if confirm && !super::daemon_desired_stopped()? {
        crate::server::ensure_daemon_running().await?;
    }
    let _lock = if confirm { Some(state::lock()?) } else { None };
    let plan = plan(origin, listen).await?;
    if !confirm {
        let service_file = supervisor::path(&plan.config)?;
        return crate::output::print_json(
            &serde_json::json!({"dry_run":true,"hosting":plan.config,"service_file":service_file,"service_configuration":plan.rendering,"startup":plan.startup,"effect":"install an owned user service and publish only the selected HTTPS port; local provider work remains on this host"}),
            format,
        );
    }
    let startup = plan.startup.clone();
    let config = apply(plan, &|_| {}).await?;
    crate::output::print_json(
        &serde_json::json!({"dry_run":false,"hosting":config,"startup":startup,"tls_health_verified":true,"anonymous_ipc_rejected":true}),
        format,
    )
}

pub(super) async fn status(format: crate::cli::OutputFormat) -> anyhow::Result<()> {
    let hosting = state::read()?;
    let authority = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Status,
    })
    .await;
    if hosting.is_none() && authority.is_err() {
        return Err(authority
            .err()
            .unwrap_or_else(|| anyhow::anyhow!("Local host unavailable")));
    }
    let clients = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Clients,
    })
    .await
    .ok();
    let sessions = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Sessions,
    })
    .await
    .ok();
    let browsers = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::BrowserSessions,
    })
    .await
    .ok();
    crate::output::print_json(
        &serde_json::json!({"browser_sessions":browsers,"hosting":hosting,"local_host_available":authority.is_ok(),"authority":authority.ok(),"clients":clients,"presence":sessions}),
        format,
    )
}

pub(super) async fn resume(step: &dyn Fn(&str)) -> anyhow::Result<Hosting> {
    let _lock = state::lock()?;
    apply(start_plan().await?, step).await
}

async fn start_plan() -> anyhow::Result<Plan> {
    let previous = state::read()?.ok_or_else(|| {
        anyhow::anyhow!("This computer does not share its mail yet. Set it up: mxr serve setup")
    })?;
    let config = Hosting {
        executable: std::env::current_exe()?,
        enabled: true,
        daemon_enabled: true,
        ..previous.clone()
    };
    proxy::prerequisites(&config).await?;
    let startup = supervisor::prerequisites().await?;
    let rendering = supervisor::render(&config, cfg!(target_os = "macos"))?;
    supervisor::check_install(&config, Some(&previous))?;
    Ok(Plan {
        config,
        startup,
        previous: Some(previous),
        rendering,
    })
}

pub(super) async fn start(confirm: bool, format: crate::cli::OutputFormat) -> anyhow::Result<()> {
    if !confirm {
        let config = start_plan().await?.previous;
        return crate::output::print_json(
            &serde_json::json!({"dry_run":true,"hosting":config,"effect":"enable hosting and local daemon recovery"}),
            format,
        );
    }
    let config = resume(&|_| {}).await?;
    crate::output::print_json(
        &serde_json::json!({"dry_run":false,"hosting":config,"tls_health_verified":true}),
        format,
    )
}

pub(super) async fn stop(
    all: bool,
    confirm: bool,
    format: crate::cli::OutputFormat,
) -> anyhow::Result<()> {
    crate::output::print_json(&halt(all, confirm).await?, format)
}

pub(super) async fn halt(all: bool, confirm: bool) -> anyhow::Result<serde_json::Value> {
    let _lock = if confirm { Some(state::lock()?) } else { None };
    let Some(mut config) = state::read()? else {
        return Ok(serde_json::json!({"configured":false,"stopped":true}));
    };
    let current = workspace().await;
    let original_pid = match local(Request::GetStatus).await {
        Ok(ResponseData::Status { daemon_pid, .. }) => daemon_pid,
        _ => None,
    };
    let original_started = original_pid.and_then(mxr_sdk::process_probe::start_time);
    if let Ok(identity) = &current {
        anyhow::ensure!(
            identity == &config.workspace,
            "Local workspace changed; refusing to stop a different owner"
        );
    }
    if all && current.is_err() {
        runner::verify_offline_owner(&config).await?;
    }
    let registrations = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Clients,
    })
    .await
    .ok();
    let impact = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Drain {
            dry_run: true,
            deadline_seconds: 5,
        },
    })
    .await
    .ok();
    if !confirm {
        return Ok(
            serde_json::json!({"dry_run":true,"hosting":config,"scope":if all{"host_and_daemon"}else{"remote_hosting"},"registrations":registrations,"impact":impact,"deadline_seconds":5,"effect":"close remote admission, stop the owned user service and remove its exact proxy; accepted mail remains durable"}),
        );
    }
    let _drain_guard = mxr_config::begin_hosting_drain("hosting_stop", 30)?;
    config.enabled = false;
    if all {
        config.daemon_enabled = false;
    }
    state::write(&config)?;
    let drain = drain_remote().await;
    let service_stop = supervisor::stop(&config).await;
    let proxy_remove = proxy::remove(&config).await;
    if proxy_remove.is_ok() {
        config.mapping_installed = false;
        state::write(&config)?;
    }
    let daemon_stop = if all {
        match workspace().await {
            Ok(actual) if actual == config.workspace => local(Request::Shutdown).await.map(|_| ()),
            Ok(_) => Err(anyhow::anyhow!(
                "Workspace changed during stop; daemon left running"
            )),
            Err(_) => Ok(()),
        }
    } else {
        Ok(())
    };
    service_stop?;
    proxy_remove?;
    if all {
        anyhow::ensure!(owner_stopped(&config,original_pid,original_started.as_deref()).await,"Sharing is stopped, but mxr on this computer is still shutting down. Check it: mxr status");
    } else {
        daemon_stop?;
        if current.is_ok() {
            drain?;
        }
    }
    Ok(
        serde_json::json!({"dry_run":false,"hosting":config,"stopped":true,"daemon_stop_requested":all}),
    )
}

pub(super) async fn drain_remote() -> anyhow::Result<()> {
    let response = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Drain {
            dry_run: false,
            deadline_seconds: 5,
        },
    })
    .await?;
    let ResponseData::RemoteAuthority {
        response: mxr_protocol::RemoteResponse::Drain { status, .. },
    } = response
    else {
        anyhow::bail!("Unexpected remote drain response")
    };
    let remaining =
        drain_notice_remaining(status.deadline_at, chrono::Utc::now().timestamp_millis());
    tokio::time::sleep(remaining).await;
    Ok(())
}
fn drain_notice_remaining(deadline_at: Option<i64>, now_millis: i64) -> Duration {
    Duration::from_millis(
        deadline_at
            .map_or(5000, |at| {
                at.saturating_mul(1000).saturating_sub(now_millis)
            })
            .clamp(0, 5000) as u64,
    )
}
async fn owner_stopped(config: &Hosting, pid: Option<u32>, started: Option<&str>) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let original_gone = match pid {
            Some(pid) => {
                !crate::server::process_is_alive(pid)
                    || started.is_some_and(|before| {
                        mxr_sdk::process_probe::start_time(pid)
                            .as_deref()
                            .is_some_and(|current| current != before)
                    })
            }
            None => match std::fs::read_to_string(config.data_dir.join("daemon.pid")) {
                Ok(value) => value
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .is_some_and(|pid| !crate::server::process_is_alive(pid)),
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            },
        };
        if original_gone
            && !matches!(
                crate::server::inspect_socket_state(&config.socket).await,
                crate::server::SocketState::Reachable
            )
        {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
pub(super) async fn stop_daemon(confirm: bool) -> anyhow::Result<()> {
    let format = crate::cli::OutputFormat::Json;
    if state::read()?.is_some() {
        return stop(true, confirm, format).await;
    }
    let impact = local(Request::RemoteAuthority {
        request: mxr_protocol::RemoteRequest::Drain {
            dry_run: !confirm,
            deadline_seconds: 5,
        },
    })
    .await?;
    if !confirm {
        return crate::output::print_json(
            &serde_json::json!({"dry_run":true,"scope":"daemon","impact":impact}),
            format,
        );
    }
    drain_remote().await?;
    local(Request::Shutdown).await?;
    crate::output::print_json(
        &serde_json::json!({"dry_run":false,"daemon_stop_requested":true}),
        format,
    )
}

pub(super) fn serves(body: &serde_json::Value, socket: &std::path::Path) -> bool {
    body["service"] == "mxr-remote-gateway"
        && body["profile_id"] == mxr_web::remote_gateway::profile_id(socket)
}
fn health_matches(body: &serde_json::Value, config: &Hosting) -> bool {
    serves(body, &config.socket) && body["protocol_version"] == mxr_protocol::IPC_PROTOCOL_VERSION
}
pub(super) async fn gateway_answers(base: &str, socket: &std::path::Path) -> bool {
    let health = async {
        public_client()?
            .get(format!("{base}/api/v1/health"))
            .send()
            .await?
            .json::<serde_json::Value>()
            .await
    };
    health.await.is_ok_and(|body| serves(&body, socket))
}
async fn wait_local(config: &Hosting) -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    for _ in 0..50 {
        if let Ok(response) = client
            .get(format!("http://{}/api/v1/health", config.listen))
            .send()
            .await
        {
            if response.status().is_success() {
                if let Ok(body) = response.json::<serde_json::Value>().await {
                    if health_matches(&body, config) {
                        return Ok(());
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!(
        "The sharing service did not start. See why: {}",
        supervisor::log_command(config)
    )
}
pub(super) async fn answers_publicly(config: &Hosting) -> anyhow::Result<()> {
    let health = public_client()?
        .get(format!("{}/api/v1/health", config.public_origin))
        .send()
        .await?;
    anyhow::ensure!(
        health.status().is_success(),
        "Public TLS gateway health failed"
    );
    let body = health.json::<serde_json::Value>().await?;
    anyhow::ensure!(
        health_matches(&body, config),
        "Public gateway identity/protocol did not match the installed build"
    );
    Ok(())
}
fn public_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
}
async fn verify_public(config: &Hosting) -> anyhow::Result<()> {
    use base64::Engine as _;
    let deadline = tokio::time::Instant::now() + FIRST_CERTIFICATE;
    while let Err(error) = answers_publicly(config).await {
        if tokio::time::Instant::now() >= deadline {
            return Err(error.context(format!(
                "{} did not answer over HTTPS. The mail service itself runs. Check the address with `tailscale serve status`, then run mxr serve setup again",
                config.public_origin
            )));
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let client = public_client()?;
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(std::io::Error::other)?;
    let response = client
        .get(format!("{}/api/v1/remote/ipc", config.public_origin))
        .header("connection", "Upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header(
            "sec-websocket-key",
            base64::engine::general_purpose::STANDARD.encode(nonce),
        )
        .send()
        .await?;
    anyhow::ensure!(
        response.status() == reqwest::StatusCode::UNAUTHORIZED,
        "Public gateway did not reject anonymous IPC"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
