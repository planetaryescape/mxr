//! The daemon's socket and pid files: where they live, what they record, and
//! whether the socket answers. The daemon writes them; the CLI reads them to
//! start, adopt, restart or stop it.

use mxr_transport::{Connector, TransportError, UnixConnector};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SOCKET_PROBE_ATTEMPTS: usize = 5;
const SOCKET_PROBE_DELAY: Duration = Duration::from_millis(100);

/// The daemon socket path every CLI-side operation agrees on. The daemon's
/// bind, autostart, the liveness/stale probe, doctor's reachability check, and
/// the request path (`IpcClient`) all resolve here, so start / probe / request
/// can never disagree. `MXR_DAEMON_ADDR` (`unix://<path>`) takes precedence over
/// `MXR_SOCKET_PATH` / the per-instance default; only `unix://` exists this
/// phase.
///
/// The standalone `mxr-tui` / `mxr-web` / `mxr-mcp` clients still resolve their
/// socket through `mxr_config::socket_path()` and do NOT yet honor
/// `MXR_DAEMON_ADDR`; that adoption lands in phase 5 (see decision log D053).
pub fn resolve_daemon_socket() -> anyhow::Result<PathBuf> {
    match resolve_daemon_addr()? {
        mxr_transport::TransportAddr::Unix(path) => Ok(path),
        mxr_transport::TransportAddr::Tcp(_) | mxr_transport::TransportAddr::Cmd(_) => {
            Ok(mxr_config::socket_path())
        }
    }
}

/// The resolved client transport address (honors `MXR_DAEMON_ADDR`). The single
/// source every client-side connect agrees on — `unix://`, `tcp://<host:port>`,
/// or `cmd://<command>`. Unix is the default when `MXR_DAEMON_ADDR` is unset.
pub fn resolve_daemon_addr() -> anyhow::Result<mxr_transport::TransportAddr> {
    mxr_transport::TransportAddr::resolve(mxr_config::socket_path())
        .map_err(|error| anyhow::anyhow!("invalid {}: {error}", mxr_transport::DAEMON_ADDR_ENV))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketState {
    Reachable,
    Stale,
    Missing,
}

pub async fn inspect_socket_state(path: &std::path::Path) -> SocketState {
    if !path.exists() {
        return SocketState::Missing;
    }

    if socket_accepts_connections(path).await {
        SocketState::Reachable
    } else {
        SocketState::Stale
    }
}

async fn socket_accepts_connections(path: &Path) -> bool {
    let connector = UnixConnector::new(path.to_path_buf());
    for attempt in 0..SOCKET_PROBE_ATTEMPTS {
        match connector.connect().await {
            Ok(_io) => return true,
            Err(TransportError::Connect { source, .. })
                if should_retry_socket_probe(&source) && attempt + 1 < SOCKET_PROBE_ATTEMPTS =>
            {
                tokio::time::sleep(SOCKET_PROBE_DELAY).await;
            }
            Err(_) => return false,
        }
    }

    false
}

fn should_retry_socket_probe(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
    )
}

pub fn daemon_pid_file_path() -> PathBuf {
    mxr_config::data_dir().join("daemon.pid")
}

/// Clear the pid file only if it still names this process. A successor
/// daemon overwrites the pid file when it starts; deleting it then would
/// leave the successor undiscoverable by `live_daemon_pid`.
pub fn clear_daemon_pid_file_if_owned() {
    if read_daemon_pid_file() == Some(std::process::id()) {
        clear_daemon_pid_file();
    } else {
        tracing::info!(target: "mxr::server", "leaving daemon pid file untouched: it no longer names this process");
    }
}

pub fn write_daemon_pid_file() -> anyhow::Result<()> {
    write_daemon_pid_file_with_fake_only(false)
}

pub fn write_daemon_pid_file_with_fake_only(fake_only_accounts: bool) -> anyhow::Result<()> {
    let pid_path = daemon_pid_file_path();
    if let Some(parent) = pid_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(pid_path, std::process::id().to_string())?;
    write_daemon_identity_file_with_fake_only(fake_only_accounts);
    Ok(())
}

pub fn clear_daemon_pid_file() {
    let _ = std::fs::remove_file(daemon_pid_file_path());
    let _ = std::fs::remove_file(daemon_identity_file_path());
}

pub fn read_daemon_pid_file() -> Option<u32> {
    std::fs::read_to_string(daemon_pid_file_path())
        .ok()?
        .trim()
        .parse()
        .ok()
}

pub fn daemon_identity_file_path() -> PathBuf {
    mxr_config::data_dir().join("daemon.identity")
}

/// What the daemon of this profile is, recorded next to its pid.
///
/// The pid file says *which number*; on its own that is not identity, because
/// the OS recycles pids and this profile's daemon may have exited without
/// clearing the file. `started_at` is what makes the record exact: it belongs
/// to one process for that process's whole life and to no successor that
/// inherits the number. The rest is provenance — it catches a data directory
/// copied or shared between profiles.
///
/// It lives beside the pid file rather than inside it so a binary older than
/// this record still reads `daemon.pid` as the plain number it has always
/// been. A missing record is normal (daemons before this change wrote none)
/// and drops the caller back to a weaker check.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DaemonIdentity {
    pub pid: u32,
    pub started_at: String,
    /// Which binary is serving this profile. Nothing reads it — it is here for
    /// the person reading a bug report, who otherwise cannot tell which of
    /// several mxr builds on the machine owns the daemon.
    pub exe: String,
    pub instance: String,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    #[serde(default)]
    pub fake_only_accounts: bool,
}

pub fn normalize_profile_path(path: &std::path::Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    if path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            return cwd.join(path);
        }
    }
    path.to_path_buf()
}

impl DaemonIdentity {
    pub fn of_this_process() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Some(Self {
            pid: std::process::id(),
            started_at: crate::process_probe::start_time(std::process::id())?,
            exe: std::fs::canonicalize(&exe)
                .unwrap_or(exe)
                .display()
                .to_string(),
            instance: mxr_config::app_instance_name(),
            config_dir: normalize_profile_path(&mxr_config::config_dir()),
            data_dir: normalize_profile_path(&mxr_config::data_dir()),
            fake_only_accounts: false,
        })
    }

    /// Whether this record was written by a daemon of the profile the current
    /// process resolves.
    pub fn describes_our_profile(&self) -> bool {
        self.instance == mxr_config::app_instance_name()
            && normalize_profile_path(&self.config_dir)
                == normalize_profile_path(&mxr_config::config_dir())
            && normalize_profile_path(&self.data_dir)
                == normalize_profile_path(&mxr_config::data_dir())
    }
}

pub fn write_daemon_identity_file() {
    write_daemon_identity_file_with_fake_only(false);
}

pub fn write_daemon_identity_file_with_fake_only(fake_only_accounts: bool) {
    let Some(mut identity) = DaemonIdentity::of_this_process() else {
        tracing::info!(target: "mxr::server", "could not record daemon identity; pid-file adoption falls back to argv");
        return;
    };
    identity.fake_only_accounts = fake_only_accounts;
    write_identity_record(&identity);
}

/// Persist an identity record, saying so when it does not land.
///
/// A record that fails to write is not a small loss: the next run drops back
/// to the argv check, which cannot tell this daemon from a recycled pid
/// running some other mxr daemon. Failing silently leaves that degradation
/// invisible in the one place — the log — where a kill-safety question gets
/// answered after the fact.
pub fn write_identity_record(identity: &DaemonIdentity) {
    let path = daemon_identity_file_path();
    match toml::to_string(identity) {
        Ok(rendered) => {
            if let Err(error) = std::fs::write(&path, rendered) {
                tracing::warn!(
                    target: "mxr::server",
                    %error,
                    path = %path.display(),
                    "could not write the daemon identity record; pid-file adoption falls back to argv"
                );
            }
        }
        Err(error) => tracing::warn!(
            target: "mxr::server",
            %error,
            path = %path.display(),
            "could not render the daemon identity record"
        ),
    }
}

pub fn clear_fake_only_identity_record() -> std::io::Result<()> {
    let path = daemon_identity_file_path();
    if !path.try_exists()? {
        return Ok(());
    }
    if let Some(mut existing) = read_daemon_identity_file() {
        if !existing.fake_only_accounts {
            return Ok(());
        }
        existing.fake_only_accounts = false;
        let rendered =
            toml::to_string(&existing).map_err(|error| std::io::Error::other(error.to_string()))?;
        std::fs::write(&path, rendered)?;
        return Ok(());
    }
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn read_daemon_identity_file() -> Option<DaemonIdentity> {
    toml::from_str(&std::fs::read_to_string(daemon_identity_file_path()).ok()?).ok()
}
