#![cfg_attr(
    test,
    expect(
        clippy::panic,
        reason = "tests panic with diagnostic context for direct failures"
    )
)]

mod service_takeover;

use crate::cli_error::CliError;
use crate::ipc_client::IpcClient;
pub(crate) use mxr_protocol::classify_health;
use mxr_protocol::{Request, Response, ResponseData};
use mxr_sdk::daemon_process::{
    clear_daemon_pid_file, daemon_identity_file_path, daemon_pid_file_path, normalize_profile_path,
    read_daemon_identity_file, read_daemon_pid_file, write_identity_record, DaemonIdentity,
};
pub(crate) use mxr_sdk::daemon_process::{
    inspect_socket_state, resolve_daemon_addr, resolve_daemon_socket, SocketState,
};
use nix::errno::Errno;
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
pub(crate) use service_takeover::take_over_from_client_daemon;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STATUS_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const ORPHAN_DAEMON_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a restart waits for the previous daemon process to fully exit
/// before spawning its successor. Graceful shutdown can take connection
/// drain (5s) + runtime-task drain (5s) + final flushes; matches the window
/// `shutdown_daemon_for_maintenance` already allows.
const DAEMON_EXIT_DRAIN_TIMEOUT: Duration = Duration::from_secs(12);
const SERVICE_RESTART_TIMEOUT: Duration = Duration::from_secs(300);

/// Resolve the daemon socket for a Unix-only client surface (the standalone
/// `mxr web` bridge). It rejects paired remotes and `tcp://` / `cmd://` rather
/// than dialing an unrelated local socket.
pub(crate) fn resolve_daemon_socket_unix_only() -> anyhow::Result<PathBuf> {
    if selected_daemon_target()?.is_paired_remote() {
        anyhow::bail!(
            "`mxr web` is unavailable for a paired remote connection; use the CLI, TUI, or MCP client"
        );
    }
    match resolve_daemon_addr()? {
        mxr_transport::TransportAddr::Unix(path) => Ok(path),
        mxr_transport::TransportAddr::Tcp(_) | mxr_transport::TransportAddr::Cmd(_) => {
            anyhow::bail!(
                "`mxr web` supports only unix:// daemon addresses; {} is tcp:// or cmd:// — use the mxr CLI for those",
                mxr_transport::DAEMON_ADDR_ENV
            )
        }
    }
}

/// Build the CLI's daemon connector from `MXR_DAEMON_ADDR`. `unix://` keeps the
/// path-based Unix connector (and the whole autostart/stale-socket story);
/// `tcp://` dials loopback with the resolved bearer token (env
/// `MXR_DAEMON_TOKEN` > token file); `cmd://` spawns the command and pipes its
/// stdio (SSH / container bridges). Token/cmd transports do not autostart a
/// local daemon.
pub(crate) fn selected_daemon_target() -> anyhow::Result<mxr_sdk::SelectedDaemonTarget> {
    mxr_sdk::SelectedDaemonTarget::resolve(mxr_config::socket_path(), || {
        mxr_config::resolve_daemon_token(false).map_err(std::io::Error::other)
    })
    .map_err(anyhow::Error::new)
}

fn supervised_hosting_drain_reason(
    service_installed: bool,
    marker: Option<&mxr_config::HostingDrainMarker>,
    now: i64,
    pid_alive: impl FnOnce(u32) -> bool,
) -> Option<String> {
    if !service_installed {
        return None;
    }
    let marker = marker?;
    if marker.deadline_at <= now || marker.pid == 0 || !pid_alive(marker.pid) {
        return None;
    }
    Some(format!(
        "Supervised hosting is actively draining ({}; pid {}); refusing to autostart an unsupervised local daemon. Wait for the supervisor transition to finish or inspect `mxr serve status`",
        marker.reason, marker.pid
    ))
}

fn reject_autostart_during_supervised_drain() -> anyhow::Result<()> {
    let service_installed = mxr_config::hosting_service_installed()?;
    if !service_installed {
        return Ok(());
    }
    let marker = mxr_config::read_hosting_drain_marker()?;
    if let Some(reason) = supervised_hosting_drain_reason(
        service_installed,
        marker.as_ref(),
        chrono::Utc::now().timestamp(),
        process_is_alive,
    ) {
        return Err(CliError::daemon_unavailable(reason));
    }
    Ok(())
}

async fn reject_if_supervised_daemon_draining(sock_path: &Path) -> anyhow::Result<()> {
    reject_autostart_during_supervised_drain()?;
    if !mxr_config::hosting_service_installed()? {
        return Ok(());
    }
    let sessions = tokio::time::timeout(Duration::from_secs(2), async {
        let mut client = IpcClient::connect_to(sock_path).await?;
        client
            .request(Request::RemoteAuthority {
                request: mxr_protocol::RemoteRequest::Sessions,
            })
            .await
    })
    .await;
    if matches!(
        sessions,
        Ok(Ok(Response::Ok {
            data: ResponseData::RemoteAuthority {
                response: mxr_protocol::RemoteResponse::Sessions {
                    status: mxr_protocol::RemoteSessions { draining: true, .. },
                },
            },
        }))
    ) {
        return Err(CliError::daemon_unavailable(
            "Supervised hosting is actively draining; refusing to restart or spawn an unsupervised local daemon. Wait for the supervisor transition to finish or inspect `mxr serve status`",
        ));
    }
    Ok(())
}

pub(crate) fn note_open_connection_request() {
    use mxr_config::connection_state;
    if std::env::var("MXR_DAEMON_ADDR").is_ok_and(|address| !address.trim().is_empty()) {
        return;
    }
    let Ok(state) = connection_state::read(&connection_state::path()) else {
        return;
    };
    if let (Some(pending), None) = (&state.pending_pairing, &state.selected) {
        let host = pending.origin.trim_start_matches("https://");
        eprintln!("Note: {host} has not let this computer in yet, so this is this computer's own mail. To finish: mxr connect");
    }
}

pub async fn ensure_daemon_running() -> anyhow::Result<()> {
    if selected_daemon_target()?.is_remote() {
        return Ok(());
    }
    anyhow::ensure!(!crate::commands::serve::daemon_desired_stopped()?,"This hosted daemon was explicitly stopped. Run `mxr serve start` to resume hosting or `mxr daemon` to start only the local owner; client reconnects cannot reverse the stopped state");
    let sock_path = resolve_daemon_socket()?;
    let autostart_enabled = mxr_sdk::daemon_autostart_enabled();

    let socket_state = inspect_socket_state(&sock_path).await;
    if matches!(socket_state, SocketState::Reachable) {
        if !autostart_enabled {
            return ensure_supervised_daemon_compatible(&sock_path).await;
        }
        return ensure_current_daemon_matches_binary(&sock_path).await;
    }

    if !autostart_enabled {
        return Err(CliError::daemon_unavailable(format!(
            "{} ({})",
            mxr_sdk::daemon_autostart_disabled_message(),
            sock_path.display()
        )));
    }

    reject_autostart_during_supervised_drain()?;

    match recover_from_broken_socket(&sock_path).await {
        BrokenSocketRecovery::SocketAlive => {
            return ensure_current_daemon_matches_binary(&sock_path).await
        }
        BrokenSocketRecovery::RestartDaemon(daemon) => {
            return recover_broken_running_daemon(
                &sock_path,
                &daemon,
                "Restarting daemon to recover from a missing IPC socket...",
            )
            .await
        }
        BrokenSocketRecovery::StartFresh => {
            if matches!(socket_state, SocketState::Stale) {
                let _ = std::fs::remove_file(&sock_path);
                clear_daemon_pid_file();
            }
        }
    }

    spawn_daemon_process(&sock_path, "Starting daemon...").await
}

async fn ensure_supervised_daemon_compatible(sock_path: &std::path::Path) -> anyhow::Result<()> {
    let snapshot = fetch_daemon_status_snapshot_from_path(sock_path, STATUS_REQUEST_TIMEOUT)
        .await
        .map_err(|error| {
            CliError::daemon_unavailable(format!(
                "{} ({}) — daemon status failed: {error}",
                mxr_sdk::daemon_autostart_disabled_message(),
                sock_path.display()
            ))
        })?;
    if daemon_requires_restart(
        snapshot.protocol_version,
        snapshot.daemon_version.as_deref(),
        snapshot.daemon_build_id.as_deref(),
    ) {
        return Err(CliError::daemon_incompatible(format!(
            "The supervised daemon at {} is incompatible with this mxr binary. Update or restart it through the service manager; mxr did not replace the supervised process.",
            sock_path.display()
        )));
    }
    Ok(())
}

/// Work out how to recover a socket that just failed its liveness probe.
///
/// Asking the socket who owns it is the one authoritative identity check
/// available — the daemon reports its own pid — so it runs first, and it also
/// closes the race where a daemon comes up between the probe and this
/// decision.
async fn recover_from_broken_socket(sock_path: &Path) -> BrokenSocketRecovery {
    let socket_owner_pid =
        fetch_daemon_status_snapshot_from_path(sock_path, STATUS_REQUEST_TIMEOUT)
            .await
            .ok()
            .and_then(|snapshot| snapshot.daemon_pid);
    classify_broken_socket(live_daemon_pid, socket_owner_pid)
}

pub async fn restart_daemon() -> anyhow::Result<()> {
    let sock_path = resolve_daemon_socket()?;
    restart_daemon_process(
        &sock_path,
        None,
        "Restarting daemon to match the current binary...",
    )
    .await
}

pub async fn ensure_daemon_supports_tui() -> anyhow::Result<()> {
    let target = selected_daemon_target()?;
    let Some(sock_path) = target.unix_path() else {
        return Ok(());
    };
    let snapshot =
        match fetch_daemon_status_snapshot_from_path(sock_path, STATUS_REQUEST_TIMEOUT).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                if daemon_responds_to_ping(sock_path, Duration::from_secs(2)).await {
                    eprintln!(
                    "Daemon status check failed ({error}); daemon is responsive, launching anyway."
                );
                    return Ok(());
                }
                return Err(error);
            }
        };

    if snapshot.protocol_version >= mxr_protocol::IPC_PROTOCOL_VERSION {
        Ok(())
    } else {
        anyhow::bail!(
            "The running daemon is using IPC protocol {} but this TUI expects {}. Restart the existing daemon after upgrading, then rerun `mxr`.",
            snapshot.protocol_version,
            mxr_protocol::IPC_PROTOCOL_VERSION
        )
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DaemonStatusSnapshot {
    pub daemon_pid: Option<u32>,
    pub protocol_version: u32,
    pub daemon_version: Option<String>,
    pub daemon_build_id: Option<String>,
}

pub(crate) fn daemon_requires_restart(
    protocol_version: u32,
    daemon_version: Option<&str>,
    daemon_build_id: Option<&str>,
) -> bool {
    !mxr_sdk::daemon_matches_current_binary(protocol_version, daemon_version, daemon_build_id)
}

pub(crate) fn process_is_alive(pid: u32) -> bool {
    match kill(Pid::from_raw(pid as i32), None) {
        Ok(()) | Err(Errno::EPERM) => true,
        Err(Errno::ESRCH) => false,
        Err(_) => false,
    }
}

/// How a pid earned the right to be signalled, so the same evidence can be
/// re-checked when the signal is about to go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DaemonEvidence {
    /// Named by this profile's pid file, which only this profile's daemon
    /// writes. The file establishes the profile, so re-checking it must not
    /// demand a matching environment: a daemon started by hand from another
    /// shell is still ours. Nor a matching `--instance`, which verification
    /// weighs but this cannot: the re-check runs where the start times agree
    /// or are both missing, and a wrong answer here goes straight to clearing
    /// the lifecycle files with no scan left to rescue it.
    PidFile,
    /// Found by scanning `ps`. Nothing on the file system vouched for it —
    /// identity came from the executable and the process environment, so both
    /// are what get re-checked.
    ProcessScan,
}

/// A pid together with the evidence that it was this profile's daemon at the
/// moment it was verified.
#[derive(Debug, Clone, PartialEq, Eq)]
struct VerifiedDaemon {
    pid: u32,
    evidence: DaemonEvidence,
    /// Start time as observed during verification. Nothing else distinguishes
    /// a process from a successor that inherited its number.
    started_at: Option<String>,
}

impl VerifiedDaemon {
    fn verify(pid: u32, evidence: DaemonEvidence) -> Self {
        Self {
            pid,
            evidence,
            started_at: mxr_sdk::process_probe::start_time(pid),
        }
    }

    /// Whether this pid is still the process that was verified.
    ///
    /// Time passes between deciding to restart a daemon and signalling it —
    /// the status probe in between can take seconds, and asking a wedged
    /// daemon for status is itself a reason for it to exit. If it exits and
    /// the OS hands its number to something else, the signal lands on a
    /// stranger. Re-running the evidence with the signal in hand closes that
    /// window, for the cost of one `ps` call on a path that is already
    /// restarting a daemon.
    fn is_unchanged(&self) -> bool {
        Self::still_the_same_process(
            self.started_at.as_deref(),
            self.evidence,
            mxr_sdk::process_probe::start_time(self.pid).as_deref(),
            || {
                mxr_sdk::process_probe::command_words(self.pid)
                    .map(|words| command_runs_a_daemon(&words))
            },
            || process_runs_our_profile(self.pid),
        )
    }

    /// The re-check itself, over observations rather than a live pid.
    fn still_the_same_process(
        started_at: Option<&str>,
        evidence: DaemonEvidence,
        observed_start_time: Option<&str>,
        runs_daemon_argv: impl FnOnce() -> Option<bool>,
        runs_our_profile: impl FnOnce() -> bool,
    ) -> bool {
        match (started_at, observed_start_time) {
            (Some(before), Some(now)) if before != now => return false,
            (Some(_), None) => return false,
            _ => {}
        }
        let daemon_argv = runs_daemon_argv();
        if daemon_argv == Some(false) {
            return false;
        }
        match evidence {
            DaemonEvidence::PidFile if started_at.is_some() => true,
            DaemonEvidence::PidFile => daemon_argv == Some(true) && runs_our_profile(),
            DaemonEvidence::ProcessScan => runs_our_profile(),
        }
    }
}

/// What to do about a daemon that looked broken.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BrokenSocketRecovery {
    /// The socket answered after all — whatever the earlier probe saw was
    /// transient. Leave every process alone.
    SocketAlive,
    /// This profile's daemon, alive behind a socket it can no longer serve.
    /// Restarting it is what rebuilds the socket.
    RestartDaemon(VerifiedDaemon),
    /// Nothing provably ours is running. Start a fresh daemon rather than
    /// signalling a process we cannot identify.
    StartFresh,
}

/// Decide what a broken socket means, given who — if anyone — answers on the
/// socket right now, and a way to look for this profile's daemon.
///
/// A live answer wins outright, whatever pid it names: a daemon serving our
/// socket is not something to kill, and a mismatched pid means the candidate
/// was never ours. Only when nobody answers may a candidate be restarted, and
/// only candidates whose identity we can prove ever reach here.
///
/// Looking for the candidate is a closure rather than a value because looking
/// is not free of consequence: it clears a stale pid file and stamps an
/// adopted one. A daemon that turns out to be alive and well must have none of
/// that done underneath it, and taking the closure is what makes that
/// impossible rather than merely true today.
fn classify_broken_socket(
    candidate: impl FnOnce() -> Option<VerifiedDaemon>,
    socket_owner_pid: Option<u32>,
) -> BrokenSocketRecovery {
    if socket_owner_pid.is_some() {
        return BrokenSocketRecovery::SocketAlive;
    }
    match candidate() {
        Some(daemon) => BrokenSocketRecovery::RestartDaemon(daemon),
        None => BrokenSocketRecovery::StartFresh,
    }
}

/// This profile's running daemon, if one can be identified. Only pids that
/// survive identity verification come back: callers signal what they get.
fn live_daemon_pid() -> Option<VerifiedDaemon> {
    if let Some(pid) = read_daemon_pid_file() {
        if process_is_alive(pid) && pid_file_still_names_our_daemon(pid) {
            return Some(VerifiedDaemon::verify(pid, DaemonEvidence::PidFile));
        }
        clear_daemon_pid_file();
    }

    let pid = fallback_live_daemon_pid_without_pid_file()?;
    let adopted = VerifiedDaemon::verify(pid, DaemonEvidence::ProcessScan);
    let _ = std::fs::write(daemon_pid_file_path(), pid.to_string());
    adopt_daemon_identity_file(&adopted);
    Some(adopted)
}

/// Record an adopted daemon so the next run can check its pid exactly instead
/// of falling back to the argv check. Everything but the start time follows
/// from having just verified it against this profile.
fn adopt_daemon_identity_file(adopted: &VerifiedDaemon) {
    let Some(started_at) = adopted.started_at.clone() else {
        let _ = std::fs::remove_file(daemon_identity_file_path());
        return;
    };
    let identity = DaemonIdentity {
        pid: adopted.pid,
        started_at,
        exe: std::env::current_exe()
            .map(|exe| {
                std::fs::canonicalize(&exe)
                    .unwrap_or(exe)
                    .display()
                    .to_string()
            })
            .unwrap_or_default(),
        instance: mxr_config::app_instance_name(),
        config_dir: normalize_profile_path(&mxr_config::config_dir()),
        data_dir: normalize_profile_path(&mxr_config::data_dir()),
        fake_only_accounts: false,
    };
    write_identity_record(&identity);
}

/// Whether the pid file's number still refers to the daemon that wrote it.
///
/// The file lives in this profile's data directory and only this profile's
/// daemon writes it, so the profile is already established — the one thing
/// left to rule out is the daemon having exited without clearing the file and
/// the OS having handed its number to something else.
///
/// The identity record answers that exactly, by start time. Without one (a
/// daemon older than the record, or a `ps` that would not report a start time)
/// the fallback is the weaker "is this still a process running the `daemon`
/// subcommand" — deliberately indifferent to flags and to which mxr binary it
/// is, because `mxr daemon --foreground`, `--no-bridge` and `--bridge-port`
/// are all daemons worth recovering, as is one left over from another build.
///
/// Anything unreadable counts as "still ours": deleting a live daemon's pid
/// file strands it, and the CLI then spawns a successor that dies on the
/// search-index lock.
fn pid_file_still_names_our_daemon(pid: u32) -> bool {
    let record = read_daemon_identity_file();
    let record = record
        .as_ref()
        .map(|identity| (identity, identity.describes_our_profile()));
    pid_file_verdict(
        pid,
        record,
        || mxr_sdk::process_probe::start_time(pid),
        || {
            mxr_sdk::process_probe::command_words(pid).map(|words| {
                command_runs_a_daemon(&words)
                    && !command_names_another_instance(&words, &mxr_config::app_instance_name())
            })
        },
        || process_runs_our_profile(pid),
    )
}

/// Decide whether a pid file's number still refers to the daemon that wrote it,
/// given what can be observed about that pid.
///
/// The probes are closures so the cheap answer short-circuits the expensive
/// one, and so the decision itself can be exercised without a process to point
/// at.
fn pid_file_verdict(
    pid: u32,
    record: Option<(&DaemonIdentity, bool)>,
    observed_start_time: impl FnOnce() -> Option<String>,
    runs_daemon_argv: impl FnOnce() -> Option<bool>,
    runs_our_profile: impl FnOnce() -> bool,
) -> bool {
    match record {
        Some((identity, profile_matches)) if identity.pid != pid || !profile_matches => {
            tracing::info!(
                pid,
                recorded_pid = identity.pid,
                profile_matches,
                "daemon identity record contradicts the pid file; treating it as stale"
            );
            false
        }
        Some((identity, _)) => match observed_start_time() {
            Some(started_at) => started_at == identity.started_at,
            None => runs_daemon_argv() == Some(true) && runs_our_profile(),
        },
        None => runs_daemon_argv().unwrap_or(true),
    }
}

/// Whether a command line runs mxr's `daemon` subcommand.
///
/// Flags are deliberately not constrained: `--foreground`, `--no-bridge` and
/// `--bridge-port` are all daemons worth recovering, and requiring the shape
/// autostart happens to use (`<exe> daemon --instance <name>`) rejected every
/// daemon a person started by hand.
fn command_runs_a_daemon(words: &[String]) -> bool {
    words.get(1).is_some_and(|word| word == "daemon")
}

fn command_names_another_instance(words: &[String], instance: &str) -> bool {
    if !cfg!(target_os = "linux") && instance.split_whitespace().count() != 1 {
        return false;
    }
    words.iter().enumerate().any(|(index, word)| {
        let named = match word.strip_prefix("--instance=") {
            Some(named) => Some(named),
            None if word == "--instance" => {
                return words.get(index + 1).is_none_or(|name| name != instance)
            }
            None => None,
        };
        named.is_some_and(|named| named != instance)
    })
}

/// Find this profile's daemon when the pid file is gone, by scanning `ps`.
///
/// `ps` reports command lines and nothing about which mxr profile a process
/// serves, so a command-line match is not identity: every mxr checkout builds
/// a binary called `mxr`, and `mxr demo` pins one instance name across every
/// profile. Adopting on that match alone had two checkouts (or two demo
/// profiles) restarting and killing each other's daemons. Every candidate is
/// therefore filtered down to the ones running our exact executable *in our
/// profile* before uniqueness is considered, and an unverifiable match counts
/// as no daemon at all.
fn fallback_live_daemon_pid_without_pid_file() -> Option<u32> {
    let current_exe = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let current_instance = mxr_config::app_instance_name();

    let commands = mxr_sdk::process_probe::all_command_lines()?
        .into_iter()
        .filter(|(_, command)| command.split_whitespace().any(|word| word == "daemon"));
    #[cfg(target_os = "linux")]
    let commands =
        commands.filter_map(|(pid, _)| Some((pid, mxr_sdk::process_probe::command_words(pid)?)));
    #[cfg(not(target_os = "linux"))]
    let commands =
        commands.map(|(pid, line)| (pid, line.split_whitespace().map(str::to_owned).collect()));
    let candidates = scan_daemon_processes(
        commands,
        std::process::id(),
        &current_exe,
        &current_instance,
    );

    let ours: Vec<u32> = candidates
        .into_iter()
        .filter(|pid| process_runs_our_profile(*pid))
        .collect();

    match ours.as_slice() {
        [pid] => Some(*pid),
        [] => None,
        more => {
            tracing::warn!(
                pids = ?more,
                "found several `{current_instance}` daemons for this profile; not adopting any"
            );
            None
        }
    }
}

/// The pids running *our* executable as `<exe> daemon [...]`.
///
/// The executable is matched by file, not by file name: two checkouts both
/// build a binary called `mxr`, and only the path tells them apart. Flags are
/// not constrained beyond `--instance`, so a daemon someone started by hand
/// with `--foreground` is still recoverable; the profile check that follows is
/// what establishes identity.
fn scan_daemon_processes(
    command_lines: impl IntoIterator<Item = (u32, Vec<String>)>,
    our_pid: u32,
    our_exe: &Path,
    instance: &str,
) -> Vec<u32> {
    let launcher = crate::service_manager::current_launcher(our_exe);
    command_lines
        .into_iter()
        .filter_map(|(pid, words)| {
            if pid == our_pid
                || !command_runs_a_daemon(&words)
                || command_names_another_instance(&words, instance)
            {
                return None;
            }
            let exe = words.first()?;
            let matches = mxr_sdk::process_probe::exe_is(exe, our_exe)
                || launcher
                    .as_ref()
                    .is_some_and(|launcher| mxr_sdk::process_probe::exe_is(exe, launcher));
            matches.then_some(pid)
        })
        .collect()
}

/// Environment variables that select which mxr profile a process resolves:
/// the explicit overrides, plus the OS directory roots the defaults are built
/// from. A daemon inherits its environment from the client that spawned it, so
/// a process serving our profile agrees with us on all of them.
const PROFILE_ENV_KEYS: &[&str] = &[
    "MXR_INSTANCE",
    "MXR_CONFIG_DIR",
    "MXR_DATA_DIR",
    "MXR_SOCKET_PATH",
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
];

/// Whether `pid` resolves the same mxr profile as this process.
///
/// Unproven counts as "no". This is the only thing standing between a `ps`
/// match and a `SIGTERM`, so a probe that cannot answer must not be read as
/// agreement.
fn process_runs_our_profile(pid: u32) -> bool {
    mxr_sdk::process_probe::environment(pid)
        .is_some_and(|environment| environment_selects_our_profile(&environment))
}

fn environment_selects_our_profile(environment: &[String]) -> bool {
    PROFILE_ENV_KEYS.iter().all(|key| {
        mxr_sdk::process_probe::environment_value(environment, key)
            == std::env::var(key).ok().as_deref()
    })
}

async fn wait_for_process_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if process_has_exited(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    process_has_exited(pid)
}

/// `kill(pid, 0)` reports zombies as alive, so a plain liveness probe can
/// never observe the exit of a daemon whose parent doesn't reap it (the TUI
/// spawns daemons and never waits on them). Treat zombies as exited, and
/// opportunistically reap the process when it is our own child.
fn process_has_exited(pid: u32) -> bool {
    {
        use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};

        // Only reaps when `pid` is our child; ECHILD otherwise, which we
        // ignore and fall through to the generic probes.
        if matches!(
            waitpid(Pid::from_raw(pid as i32), Some(WaitPidFlag::WNOHANG)),
            Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..))
        ) {
            return true;
        }
    }

    if !process_is_alive(pid) {
        return true;
    }
    process_is_zombie(pid)
}

/// There is no portable zombie probe (macOS has no procfs); shelling out to
/// `ps` matches the existing ps-based daemon discovery fallback in this file.
fn process_is_zombie(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-o", "state=", "-p", &pid.to_string()])
        .output()
        .ok()
        .is_some_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .trim_start()
                .starts_with('Z')
        })
}

fn send_signal(pid: u32, signal: Signal) -> anyhow::Result<()> {
    match kill(Pid::from_raw(pid as i32), Some(signal)) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(error) => Err(anyhow::anyhow!(
            "failed to send {signal:?} to daemon pid {pid}: {error}"
        )),
    }
}

async fn recover_broken_running_daemon(
    sock_path: &Path,
    daemon: &VerifiedDaemon,
    message: &str,
) -> anyhow::Result<()> {
    reject_autostart_during_supervised_drain()?;
    eprint!("{message}");
    let daemon_pid = daemon.pid;
    if let Some(owner) = crate::service_manager::service_owning(daemon_pid) {
        return restart_through_service_manager(sock_path, daemon_pid, &owner).await;
    }

    if daemon.is_unchanged() {
        send_signal(daemon_pid, Signal::SIGTERM)?;
        if !wait_for_process_exit(daemon_pid, ORPHAN_DAEMON_EXIT_TIMEOUT).await {
            if daemon.is_unchanged() {
                send_signal(daemon_pid, Signal::SIGKILL)?;
                if !wait_for_process_exit(daemon_pid, Duration::from_secs(1)).await {
                    eprintln!(" failed.");
                    anyhow::bail!(
                        "Broken daemon pid {daemon_pid} did not exit cleanly. Useful next steps: `mxr status`, `mxr logs --level error`, `mxr daemon --foreground`."
                    );
                }
            } else {
                tracing::info!(
                    pid = daemon_pid,
                    "daemon pid changed identity while shutting down; not escalating to SIGKILL"
                );
            }
        }
    } else {
        tracing::info!(
            pid = daemon_pid,
            "daemon pid no longer identifies the process we verified; starting a fresh daemon instead of signalling it"
        );
    }

    match recovery_cleanup(
        daemon_pid,
        inspect_socket_state(sock_path).await,
        read_daemon_pid_file(),
    ) {
        RecoveryCleanup::AlreadyRecovered => {
            eprintln!(" already recovered.");
            ensure_current_daemon_matches_binary(sock_path).await
        }
        RecoveryCleanup::ClearAndSpawn => {
            clear_daemon_pid_file();
            let _ = std::fs::remove_file(sock_path);
            spawn_daemon_process(sock_path, "").await
        }
        RecoveryCleanup::SpawnWithoutClearing => {
            tracing::info!(
                pid = daemon_pid,
                "the pid file names a replacement daemon; leaving its lifecycle files alone"
            );
            match spawn_daemon_process(sock_path, "").await {
                Ok(()) => Ok(()),
                Err(error) => {
                    if matches!(
                        inspect_socket_state(sock_path).await,
                        SocketState::Reachable
                    ) {
                        eprintln!("Another client's daemon is serving the socket; continuing.");
                        ensure_current_daemon_matches_binary(sock_path).await
                    } else {
                        Err(error)
                    }
                }
            }
        }
    }
}

/// What a recovery may do with the lifecycle files once the daemon it
/// signalled is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryCleanup {
    /// A daemon answers on the socket again. Nothing here is ours to clear,
    /// and nothing is left to start.
    AlreadyRecovered,
    /// The files still describe the daemon we signalled. Clear them and start
    /// a successor.
    ClearAndSpawn,
    /// Somebody else's replacement wrote the pid file. Start a successor —
    /// only one of the two can take the search-index lock, so the loser exits
    /// on its own — but leave files that are no longer ours.
    SpawnWithoutClearing,
}

/// Decide what a recovery does after its daemon is gone.
///
/// Two clients can observe the same broken socket and both come here for the
/// same pid. The first finishes: it clears the files and its replacement binds
/// the socket and writes a new pid file. The second is still inside the
/// graceful-exit wait, which is seconds wide — and used to clear those files
/// unconditionally, unlinking a live replacement's socket and leaving a daemon
/// that is alive, holds the index lock, and no client can reach.
///
/// The socket settles it when it answers. The pid file is the second reading
/// because a live daemon's socket probe can fail while it is busy, and a
/// replacement writes its pid only after it has bound: a number that is not
/// the one we signalled was written by a daemon that is already up.
///
/// A replacement that binds between this reading and the unlink is still
/// unprotected, but that window is two statements rather than the
/// graceful-exit wait, and the successor's own `bind` clears a stale socket
/// while holding the search-index lock — which is the authoritative guard.
fn recovery_cleanup(
    signalled_pid: u32,
    socket_state: SocketState,
    pid_file_now: Option<u32>,
) -> RecoveryCleanup {
    if matches!(socket_state, SocketState::Reachable) {
        return RecoveryCleanup::AlreadyRecovered;
    }
    match pid_file_now {
        Some(pid) if pid != signalled_pid => RecoveryCleanup::SpawnWithoutClearing,
        _ => RecoveryCleanup::ClearAndSpawn,
    }
}

async fn ensure_current_daemon_matches_binary(sock_path: &std::path::Path) -> anyhow::Result<()> {
    let snapshot = match fetch_daemon_status_snapshot_from_path(sock_path, STATUS_REQUEST_TIMEOUT)
        .await
    {
        Ok(snapshot) => snapshot,
        Err(error) => {
            if daemon_responds_to_ping(sock_path, Duration::from_secs(2)).await {
                eprintln!(
                    "Daemon status check failed ({error}); daemon is still responsive, leaving it running."
                );
                return Ok(());
            }
            reject_if_supervised_daemon_draining(sock_path).await?;
            eprintln!("Restarting daemon after failed status check: {error}");
            return restart_daemon_process(
                sock_path,
                None,
                "Restarting daemon to recover from a bad running daemon...",
            )
            .await;
        }
    };

    if !daemon_requires_restart(
        snapshot.protocol_version,
        snapshot.daemon_version.as_deref(),
        snapshot.daemon_build_id.as_deref(),
    ) {
        return Ok(());
    }

    if let Some(pid) = snapshot.daemon_pid {
        if let Some(owner) = crate::service_manager::service_owning(pid) {
            let current_exe = std::env::current_exe()?;
            if crate::service_manager::service_restart_runs(pid, &current_exe) == Some(false) {
                return keep_service_daemon_on_other_binary(&snapshot, &owner, &current_exe);
            }
        }
    }

    reject_if_supervised_daemon_draining(sock_path).await?;
    restart_daemon_process(
        sock_path,
        snapshot.daemon_pid,
        "Restarting daemon to match the current binary...",
    )
    .await
}

fn keep_service_daemon_on_other_binary(
    snapshot: &DaemonStatusSnapshot,
    owner: &crate::service_manager::ServiceOwner,
    current_exe: &std::path::Path,
) -> anyhow::Result<()> {
    let note = format!(
        "The daemon is run by {} from a different mxr binary than {}; restarting it would not change that.",
        owner.describe(),
        current_exe.display()
    );
    if snapshot.protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION {
        eprintln!("{note} Using it as is.");
        return Ok(());
    }
    Err(CliError::daemon_incompatible(format!(
        "{note} It speaks IPC protocol {} and this binary needs {}. Run the binary the service uses, or point the service at this one.",
        snapshot.protocol_version,
        mxr_protocol::IPC_PROTOCOL_VERSION
    )))
}

async fn fetch_daemon_status_snapshot_from_path(
    sock_path: &std::path::Path,
    timeout: Duration,
) -> anyhow::Result<DaemonStatusSnapshot> {
    let (_, identity) = tokio::time::timeout(
        timeout,
        mxr_sdk::IpcConnection::connect_with_identity(sock_path, mxr_protocol::ClientKind::Cli),
    )
    .await
    .map_err(|_| {
        anyhow::anyhow!(
            "Timed out waiting for daemon status from {} after {}s",
            sock_path.display(),
            timeout.as_secs()
        )
    })?
    .map_err(|error| match error {
        mxr_sdk::ClientError::Connect { path, source } => CliError::daemon_unavailable(format!(
            "Cannot connect to daemon at {}: {}. Is the daemon running? Try: mxr daemon",
            path.display(),
            source
        )),
        other => anyhow::Error::new(other),
    })?;
    let identity = identity.ok_or_else(|| anyhow::anyhow!("Unexpected daemon status response"))?;
    Ok(DaemonStatusSnapshot {
        daemon_pid: identity.daemon_pid,
        protocol_version: identity.protocol_version,
        daemon_version: identity.daemon_version,
        daemon_build_id: identity.daemon_build_id,
    })
}

async fn restart_daemon_process(
    sock_path: &std::path::Path,
    daemon_pid: Option<u32>,
    message: &str,
) -> anyhow::Result<()> {
    reject_autostart_during_supervised_drain()?;
    eprint!("{message}");

    let old_pid = daemon_pid.or_else(read_daemon_pid_file);
    if daemon_pid.is_none() && old_pid.is_some_and(|pid| !pid_file_still_names_our_daemon(pid)) {
        return Err(CliError::daemon_unavailable(
            "The recorded daemon PID does not match this profile. Check the daemon and restart it through its service manager if it has one."
                .to_string(),
        ));
    }
    if let Some((pid, owner)) = old_pid
        .and_then(|pid| crate::service_manager::service_owning(pid).map(|owner| (pid, owner)))
    {
        return restart_through_service_manager(sock_path, pid, &owner).await;
    }

    if matches!(
        inspect_socket_state(sock_path).await,
        SocketState::Reachable
    ) {
        let _ = request_shutdown().await;
        for _ in 0..30 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if !matches!(
                inspect_socket_state(sock_path).await,
                SocketState::Reachable
            ) {
                break;
            }
        }
    }

    match inspect_socket_state(sock_path).await {
        SocketState::Reachable => {
            eprintln!(" failed.");
            let pid_note = daemon_pid
                .map(|pid| format!(" (pid {pid})"))
                .unwrap_or_default();
            anyhow::bail!(
                "Existing daemon{pid_note} did not exit cleanly. Useful next steps: `mxr status`, `mxr logs --level error`, `mxr daemon --foreground`."
            );
        }
        SocketState::Stale => {
            let _ = std::fs::remove_file(sock_path);
            clear_daemon_pid_file();
        }
        SocketState::Missing => {}
    }

    if let Some(pid) = old_pid {
        if !wait_for_process_exit(pid, DAEMON_EXIT_DRAIN_TIMEOUT).await {
            eprintln!(" failed.");
            anyhow::bail!(
                "Existing daemon (pid {pid}) is still shutting down. Wait a few seconds and rerun, or check `mxr logs --level error`."
            );
        }
    }

    spawn_daemon_process(sock_path, "").await
}

fn managed_restart_is_verified(
    pid: u32,
    record: Option<(&DaemonIdentity, bool)>,
    observed_start: Option<&str>,
    expected_owner: &crate::service_manager::ServiceOwner,
    observed_owner: Option<&crate::service_manager::ServiceOwner>,
) -> bool {
    observed_owner == Some(expected_owner)
        && record.is_some_and(|(identity, profile_matches)| {
            profile_matches
                && identity.pid == pid
                && observed_start == Some(identity.started_at.as_str())
        })
}

async fn restart_through_service_manager(
    sock_path: &std::path::Path,
    old_pid: u32,
    owner: &crate::service_manager::ServiceOwner,
) -> anyhow::Result<()> {
    eprint!(" via {}", owner.describe());
    let restart_owner = owner.clone();
    let restarted = tokio::task::spawn_blocking(move || {
        let present_owner = crate::service_manager::service_owning(old_pid);
        let identity = read_daemon_identity_file();
        let record = identity.as_ref().map(|identity| (identity, identity.describes_our_profile()));
        let started_at = mxr_sdk::process_probe::start_time(old_pid);
        anyhow::ensure!(
            managed_restart_is_verified(
                old_pid, record, started_at.as_deref(), &restart_owner, present_owner.as_ref()
            ),
            "Could not verify the daemon's identity for this profile. Check the unit through its service manager."
        );
        restart_owner.restart()
    })
    .await?;
    if let Err(error) = restarted {
        eprintln!(" failed.");
        return Err(CliError::daemon_unavailable(format!(
            "Could not restart the daemon through {}: {error}",
            owner.describe()
        )));
    }

    let deadline = tokio::time::Instant::now() + SERVICE_RESTART_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if let Ok(snapshot) =
            fetch_daemon_status_snapshot_from_path(sock_path, Duration::from_secs(2)).await
        {
            if snapshot.daemon_pid.is_some_and(|pid| pid != old_pid) {
                eprintln!(" ready.");
                if daemon_requires_restart(
                    snapshot.protocol_version,
                    snapshot.daemon_version.as_deref(),
                    snapshot.daemon_build_id.as_deref(),
                ) {
                    return keep_service_daemon_on_other_binary(
                        &snapshot,
                        owner,
                        &std::env::current_exe()?,
                    );
                }
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    eprintln!(" failed.");
    Err(CliError::daemon_unavailable(format!(
        "{} did not bring up a new daemon within {}s. Check the service with its manager and `mxr logs --level error`.",
        owner.describe(),
        SERVICE_RESTART_TIMEOUT.as_secs()
    )))
}

pub(crate) async fn shutdown_daemon_for_maintenance(
    sock_path: &std::path::Path,
    wait_timeout: Duration,
) -> anyhow::Result<SocketState> {
    shutdown_daemon_for_maintenance_with_pid(sock_path, wait_timeout, read_daemon_pid_file()).await
}

async fn shutdown_daemon_for_maintenance_with_pid(
    sock_path: &std::path::Path,
    wait_timeout: Duration,
    pid_before_shutdown: Option<u32>,
) -> anyhow::Result<SocketState> {
    let mut state = inspect_socket_state(sock_path).await;
    if !matches!(state, SocketState::Reachable) {
        return Ok(state);
    }

    let _ = request_shutdown_to(sock_path).await;

    let deadline = std::time::Instant::now() + wait_timeout;
    while std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        state = inspect_socket_state(sock_path).await;
        if !matches!(state, SocketState::Reachable) {
            break;
        }
    }

    if let Some(pid) = pid_before_shutdown {
        wait_for_process_exit(pid, DAEMON_EXIT_DRAIN_TIMEOUT).await;
    }

    Ok(inspect_socket_state(sock_path).await)
}

async fn request_shutdown() -> anyhow::Result<()> {
    request_shutdown_to(&resolve_daemon_socket()?).await
}

async fn request_shutdown_to(sock_path: &std::path::Path) -> anyhow::Result<()> {
    let mut client = IpcClient::connect_to(sock_path).await?;
    match client.request(Request::Shutdown).await? {
        Response::Ok {
            data: ResponseData::Ack,
        } => Ok(()),
        other => anyhow::bail!("unexpected shutdown response: {other:?}"),
    }
}

#[cfg(test)]
async fn daemon_responds_to_status(sock_path: &std::path::Path, timeout: Duration) -> bool {
    fetch_daemon_status_snapshot_from_path(sock_path, timeout)
        .await
        .is_ok()
}

async fn daemon_responds_to_ping(sock_path: &std::path::Path, timeout: Duration) -> bool {
    let response = tokio::time::timeout(timeout, async {
        let mut client = IpcClient::connect_to(sock_path).await?;
        client.request(Request::Ping).await
    })
    .await;

    matches!(
        response,
        Ok(Ok(Response::Ok {
            data: ResponseData::Pong,
        }))
    )
}

async fn spawn_daemon_process(sock_path: &std::path::Path, prefix: &str) -> anyhow::Result<()> {
    reject_autostart_during_supervised_drain()?;
    if !prefix.is_empty() {
        eprint!("{prefix}");
    }

    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    command
        .arg("daemon")
        .env("MXR_DAEMON_CLIENT_AUTOSTART", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "linux")]
    {
        for (key, value) in [
            ("MALLOC_ARENA_MAX", "2"),
            ("MALLOC_MMAP_THRESHOLD_", "65536"),
            ("MALLOC_TRIM_THRESHOLD_", "65536"),
            ("MALLOC_TOP_PAD_", "65536"),
        ] {
            if std::env::var_os(key).is_none() {
                command.env(key, value);
            }
        }
    }
    detach_daemon_child(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| CliError::daemon_unavailable(error.to_string()))?;

    for i in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(100 * (i + 1))).await;
        if daemon_responds_to_ping(sock_path, Duration::from_millis(250)).await {
            eprintln!(" ready.");
            return Ok(());
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
    }

    if matches!(child.try_wait(), Ok(None)) {
        eprintln!();
        eprintln!(
            "Daemon is still starting — this can take a few minutes after an upgrade (database migration, search-index rebuild)."
        );
        let patient_deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        let mut next_note = tokio::time::Instant::now() + Duration::from_secs(30);
        while tokio::time::Instant::now() < patient_deadline {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if daemon_responds_to_ping(sock_path, Duration::from_millis(250)).await {
                eprintln!("Daemon ready.");
                return Ok(());
            }
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            if tokio::time::Instant::now() >= next_note {
                eprintln!("Still starting...");
                next_note = tokio::time::Instant::now() + Duration::from_secs(30);
            }
        }
    }

    eprintln!(" failed.");
    let log_path = mxr_config::data_dir().join("logs/mxr.log");
    if log_path.exists() {
        if let Ok(contents) = std::fs::read_to_string(&log_path) {
            let last_lines: Vec<&str> = contents.lines().rev().take(5).collect();
            eprintln!("Recent daemon logs:");
            for line in last_lines.into_iter().rev() {
                eprintln!("  {line}");
            }
        }
    }
    Err(CliError::daemon_unavailable(format!(
        "Failed to start daemon. Check logs at {}. Useful next steps: `mxr status`, `mxr logs --level error`, `mxr daemon --foreground`.",
        log_path.display()
    )))
}

#[cfg(unix)]
fn detach_daemon_child(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;

    // Autostarted daemons must outlive short-lived CLI invocations,
    // including shells that send SIGHUP when the command exits.
    command.process_group(0);
}

#[cfg(not(unix))]
fn detach_daemon_child(_command: &mut std::process::Command) {}

#[cfg(test)]
mod tests {
    use super::{daemon_requires_restart, daemon_responds_to_status};
    use futures::{SinkExt, StreamExt};
    use mxr_core::RemoteSecret;
    use mxr_protocol::{
        IpcCodec, IpcMessage, IpcPayload, Response, ResponseData, IPC_PROTOCOL_VERSION,
    };
    use mxr_sdk::current_daemon_build_id as current_build_id;
    use std::time::Duration;
    use tokio::net::UnixListener;
    use tokio_util::codec::Framed;

    fn verified(pid: u32) -> super::VerifiedDaemon {
        super::VerifiedDaemon {
            pid,
            evidence: super::DaemonEvidence::PidFile,
            started_at: Some("Wed Aug 20 00:11:22 2026".to_string()),
        }
    }

    #[test]
    fn saved_remote_selection_child_does_not_fall_back_to_local_web_or_daemon() {
        let Ok(socket) = std::env::var("MXR_TEST_SAVED_REMOTE_SOCKET") else {
            return;
        };
        let target = super::selected_daemon_target().unwrap();
        assert!(target.is_paired_remote());
        assert!(super::resolve_daemon_socket_unix_only().is_err());
        assert!(crate::ensure_web_target_supported(None, None).is_ok());
        assert!(crate::ensure_web_target_supported(Some("https://legacy.example"), None).is_err());
        assert!(
            crate::ensure_web_target_supported(None, Some(&crate::cli::WebAction::Stop)).is_ok()
        );

        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::ensure_daemon_running())
            .unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::ensure_daemon_supports_tui())
            .unwrap();
        assert!(!std::path::Path::new(&socket).exists());
    }

    #[test]
    fn saved_remote_selection_never_starts_a_local_fallback() {
        let directory = tempfile::tempdir().unwrap();
        let config_dir = directory.path().join("config");
        let socket = directory.path().join("should-not-be-created.sock");
        let state_path = config_dir.join("client-connection.json");
        mxr_config::connection_state::update(&state_path, None, |state| {
            state.generation = 1;
            state.selected = Some(mxr_config::connection_state::ConnectionRegistration {
                capabilities: vec![mxr_core::RemoteCapability::MailRead],
                origin: "https://fixture.example".into(),
                client_id: "fixture-client".into(),
                host_id: "fixture-host".into(),
                workspace_id: "fixture-workspace".into(),
                recovery_generation: "fixture-generation".into(),
                mail_secret: RemoteSecret::new("a".repeat(64)),
                cleanup_secret: RemoteSecret::new("b".repeat(64)),
            });
            Ok(())
        })
        .unwrap();

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "server::tests::saved_remote_selection_child_does_not_fall_back_to_local_web_or_daemon",
                "--exact",
            ])
            .env("MXR_CONFIG_DIR", &config_dir)
            .env("MXR_SOCKET_PATH", &socket)
            .env("MXR_DAEMON_AUTOSTART", "off")
            .env("MXR_TEST_SAVED_REMOTE_SOCKET", &socket)
            .env_remove("MXR_DAEMON_ADDR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!socket.exists());
    }

    #[test]
    fn broken_socket_starts_fresh_rather_than_signalling_an_unidentified_process() {
        use super::{classify_broken_socket, BrokenSocketRecovery};

        assert_eq!(
            classify_broken_socket(|| None, None),
            BrokenSocketRecovery::StartFresh
        );
        assert_eq!(
            classify_broken_socket(|| Some(verified(4242)), None),
            BrokenSocketRecovery::RestartDaemon(verified(4242))
        );
    }

    /// A real second file with the same name as this test binary, so the
    /// scan's executable check has something to actually discriminate: a path
    /// that does not exist fails `canonicalize` and would pass the test
    /// without the check ever running.
    fn decoy_binary(dir: &tempfile::TempDir) -> std::path::PathBuf {
        let ours = std::env::current_exe().expect("current exe");
        let decoy = dir.path().join(ours.file_name().expect("exe file name"));
        if std::fs::hard_link(&ours, &decoy).is_err() {
            std::fs::copy(&ours, &decoy).expect("copy test binary");
        }
        std::fs::canonicalize(&decoy).expect("canonical decoy")
    }

    #[test]
    fn daemon_scan_matches_only_our_own_executable() {
        use super::scan_daemon_processes;

        let temp = tempfile::TempDir::new().expect("temp dir");
        let install = tempfile::Builder::new()
            .prefix("mxr install ")
            .tempdir()
            .expect("installation directory with spaces");
        let ours = decoy_binary(&install);
        let neighbour = decoy_binary(&temp);
        let command = |exe: &std::path::Path, instance: &str| {
            vec![
                exe.display().to_string(),
                "daemon".to_string(),
                "--instance".to_string(),
                instance.to_string(),
            ]
        };
        let command_lines = [
            (100, command(&neighbour, "mxr-dev")),
            (200, command(&ours, "mxr-dev")),
            (300, command(&ours, "mxr-demo")),
            (400, command(std::path::Path::new("mxr"), "mxr-dev")),
            (500, vec![ours.display().to_string(), "tui".to_string()]),
            (
                600,
                vec![
                    ours.display().to_string(),
                    "daemon".to_string(),
                    "--instance=mxr-demo".to_string(),
                ],
            ),
        ];

        assert_eq!(
            scan_daemon_processes(command_lines, 999, &ours, "mxr-dev"),
            vec![200],
            "only this binary, run as a daemon for this instance, may be adopted"
        );
    }

    #[test]
    fn profile_check_accepts_our_own_environment_and_rejects_a_neighbour() {
        use super::{environment_selects_our_profile, PROFILE_ENV_KEYS};

        let ours: Vec<String> = PROFILE_ENV_KEYS
            .iter()
            .filter_map(|key| {
                std::env::var(key)
                    .ok()
                    .map(|value| format!("{key}={value}"))
            })
            .collect();
        assert!(environment_selects_our_profile(&ours));

        let mut neighbour: Vec<String> = ours
            .iter()
            .filter(|entry| !entry.starts_with("MXR_DATA_DIR="))
            .cloned()
            .collect();
        neighbour.push("MXR_DATA_DIR=/tmp/some-other-profile".to_string());
        assert!(
            !environment_selects_our_profile(&neighbour),
            "a daemon pointed at another data dir must not be adoptable"
        );

        assert!(
            !environment_selects_our_profile(&["HOME=/nowhere".to_string()]),
            "an environment that disagrees about HOME is another profile"
        );
    }

    fn identity_for(pid: u32, started_at: &str) -> super::DaemonIdentity {
        super::DaemonIdentity {
            pid,
            started_at: started_at.to_string(),
            exe: "/opt/homebrew/bin/mxr".to_string(),
            instance: "mxr".to_string(),
            config_dir: "/Users/alice/.config/mxr".into(),
            data_dir: "/Users/alice/.local/share/mxr".into(),
            fake_only_accounts: false,
        }
    }

    #[test]
    fn an_identity_record_that_contradicts_the_pid_file_rejects_it() {
        use super::pid_file_verdict;

        let other_pid = identity_for(99, "Wed Aug 20 00:11:22 2026");
        assert!(!pid_file_verdict(
            4242,
            Some((&other_pid, true)),
            || panic!("a contradicted record must not be second-guessed by a start time"),
            || Some(true),
            || true,
        ));

        let other_profile = identity_for(4242, "Wed Aug 20 00:11:22 2026");
        assert!(!pid_file_verdict(
            4242,
            Some((&other_profile, false)),
            || panic!("a contradicted record must not be second-guessed by a start time"),
            || Some(true),
            || true,
        ));

        let recycled = identity_for(4242, "Wed Aug 20 00:11:22 2026");
        assert!(!pid_file_verdict(
            4242,
            Some((&recycled, true)),
            || Some("Wed Aug 20 09:00:00 2026".to_string()),
            || Some(true),
            || true,
        ));
    }

    #[test]
    fn missing_start_time_requires_profile_verification() {
        use super::pid_file_verdict;

        let record = identity_for(4242, "Wed Aug 20 00:11:22 2026");

        assert!(pid_file_verdict(
            4242,
            Some((&record, true)),
            || Some("Wed Aug 20 00:11:22 2026".to_string()),
            || panic!("matching start time should not probe argv"),
            || panic!("matching start time should not probe profile"),
        ));
        assert!(!pid_file_verdict(
            4242,
            Some((&record, true)),
            || None,
            || Some(true),
            || false,
        ));
        assert!(!pid_file_verdict(
            4242,
            Some((&record, true)),
            || None,
            || Some(false),
            || true,
        ));
        assert!(!pid_file_verdict(
            4242,
            Some((&record, true)),
            || None,
            || None,
            || true,
        ));
        assert!(pid_file_verdict(
            4242,
            Some((&record, true)),
            || None,
            || Some(true),
            || true,
        ));
    }

    #[test]
    fn a_managed_restart_requires_a_matching_record_and_owner() {
        use crate::service_manager::ServiceOwner;

        let recorded_start = "Wed Aug 20 00:11:22 2026";
        let replacement_start = "Wed Aug 20 09:00:00 2026";
        let identity = identity_for(4242, recorded_start);
        let owner = ServiceOwner::Launchd {
            label: "local.mxr".into(),
        };
        let other_owner = ServiceOwner::Launchd {
            label: "local.other".into(),
        };
        let verified = |pid, record, start, observed_owner| {
            super::managed_restart_is_verified(pid, record, start, &owner, observed_owner)
        };

        assert!(verified(
            4242,
            Some((&identity, true)),
            Some(recorded_start),
            Some(&owner)
        ));
        assert!(!verified(4242, None, Some(recorded_start), Some(&owner)));
        assert!(!verified(
            4243,
            Some((&identity, true)),
            Some(recorded_start),
            Some(&owner)
        ));
        assert!(!verified(
            4242,
            Some((&identity, false)),
            Some(recorded_start),
            Some(&owner)
        ));
        assert!(!verified(
            4242,
            Some((&identity, true)),
            Some(replacement_start),
            Some(&owner)
        ));
        assert!(!verified(4242, Some((&identity, true)), None, Some(&owner)));
        assert!(!verified(
            4242,
            Some((&identity, true)),
            Some(recorded_start),
            Some(&other_owner)
        ));
    }

    #[test]
    fn a_pid_recycled_between_the_decision_and_the_signal_is_not_signalled() {
        use super::{DaemonEvidence, VerifiedDaemon};

        assert!(!VerifiedDaemon::still_the_same_process(
            Some("Wed Aug 20 00:11:22 2026"),
            DaemonEvidence::PidFile,
            Some("Wed Aug 20 09:00:00 2026"),
            || panic!("a changed start time settles it on its own"),
            || panic!("a changed start time settles it on its own"),
        ));

        assert!(!VerifiedDaemon::still_the_same_process(
            Some("Wed Aug 20 00:11:22 2026"),
            DaemonEvidence::PidFile,
            None,
            || panic!("a vanished process settles it on its own"),
            || panic!("a vanished process settles it on its own"),
        ));

        assert!(!VerifiedDaemon::still_the_same_process(
            None,
            DaemonEvidence::PidFile,
            None,
            || Some(true),
            || false,
        ));
        assert!(!VerifiedDaemon::still_the_same_process(
            None,
            DaemonEvidence::PidFile,
            None,
            || None,
            || true,
        ));
        assert!(VerifiedDaemon::still_the_same_process(
            None,
            DaemonEvidence::PidFile,
            None,
            || Some(true),
            || true,
        ));
    }

    #[test]
    fn a_late_recovery_does_not_clear_a_replacement_daemon_s_files() {
        use super::{recovery_cleanup, RecoveryCleanup, SocketState};

        assert_eq!(
            recovery_cleanup(4242, SocketState::Reachable, Some(5150)),
            RecoveryCleanup::AlreadyRecovered
        );
        assert_eq!(
            recovery_cleanup(4242, SocketState::Stale, Some(5150)),
            RecoveryCleanup::SpawnWithoutClearing
        );

        assert_eq!(
            recovery_cleanup(4242, SocketState::Stale, None),
            RecoveryCleanup::ClearAndSpawn
        );
        assert_eq!(
            recovery_cleanup(4242, SocketState::Missing, Some(4242)),
            RecoveryCleanup::ClearAndSpawn
        );
    }

    #[tokio::test]
    async fn wait_for_process_exit_observes_an_unreaped_child() {
        use super::wait_for_process_exit;

        let child = std::process::Command::new("true")
            .spawn()
            .expect("spawn child");
        let pid = child.id();
        std::mem::forget(child);

        assert!(
            wait_for_process_exit(pid, Duration::from_secs(5)).await,
            "zombie child must count as exited"
        );
    }

    const ZOMBIE_HOLDER_ENV: &str = "MXR_TEST_ZOMBIE_HOLDER";
    const ZOMBIE_PID_PREFIX: &str = "MXR_TEST_ZOMBIE_PID=";

    #[test]
    fn zombie_holder_helper() {
        use std::io::{Read, Write};

        if std::env::var_os(ZOMBIE_HOLDER_ENV).is_none() {
            return;
        }
        let child = std::process::Command::new("true")
            .spawn()
            .expect("spawn zombie grandchild");
        let pid = child.id();
        std::mem::forget(child);
        println!("\n{ZOMBIE_PID_PREFIX}{pid}");
        let _ = std::io::stdout().flush();
        let mut buf = [0u8; 1];
        let _ = std::io::stdin().read(&mut buf);
    }

    #[tokio::test]
    async fn shutdown_daemon_for_maintenance_does_not_wait_on_a_zombie_daemon() {
        let sock_path = std::path::PathBuf::from(format!(
            "/tmp/mxr-maint-zombie-{}.sock",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).expect("bind socket");

        let server_sock = sock_path.clone();
        let server = tokio::spawn(async move {
            let (_probe, _) = listener.accept().await.expect("accept probe");
            let (stream, _) = listener.accept().await.expect("accept shutdown");
            let mut framed = Framed::new(stream, IpcCodec::new());
            crate::test_fixtures::accept_client_declaration(
                &mut framed,
                mxr_protocol::ClientKind::Cli,
            )
            .await;
            if let Some(Ok(message)) = framed.next().await {
                let _ = framed
                    .send(IpcMessage {
                        expected_workspace: None,
                        id: message.id,
                        source: ::mxr_protocol::ClientKind::default(),
                        payload: IpcPayload::Response(Response::Ok {
                            data: ResponseData::Ack,
                        }),
                    })
                    .await;
            }
            drop(framed);
            drop(listener);
            let _ = std::fs::remove_file(&server_sock);
        });

        struct ChildGuard(std::process::Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let mut holder = ChildGuard(
            std::process::Command::new(std::env::current_exe().expect("current test binary"))
                .args([
                    "server::tests::zombie_holder_helper",
                    "--exact",
                    "--nocapture",
                ])
                .env(ZOMBIE_HOLDER_ENV, "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn zombie holder"),
        );
        let stdout = holder.0.stdout.take().expect("holder stdout");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(rest) = line.trim().strip_prefix(ZOMBIE_PID_PREFIX) {
                            if let Ok(pid) = rest.parse::<u32>() {
                                let _ = tx.send(pid);
                                break;
                            }
                        }
                    }
                }
            }
        });
        let zombie_pid = rx
            .recv_timeout(Duration::from_secs(15))
            .expect("zombie holder did not report grandchild pid within 15 s");

        let zombie_deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !super::process_is_zombie(zombie_pid) {
            assert!(
                std::time::Instant::now() < zombie_deadline,
                "grandchild pid {zombie_pid} did not become a zombie"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            super::process_is_alive(zombie_pid),
            "zombie must still appear alive to kill(pid, 0)"
        );

        let started = std::time::Instant::now();
        let state = tokio::time::timeout(
            Duration::from_secs(4),
            super::shutdown_daemon_for_maintenance_with_pid(
                &sock_path,
                Duration::from_secs(2),
                Some(zombie_pid),
            ),
        )
        .await
        .expect("maintenance shutdown must not wait 12s on a zombie")
        .expect("maintenance shutdown ok");

        server.await.expect("server join");
        drop(holder);
        assert_eq!(state, super::SocketState::Missing);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "elapsed {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn restart_required_for_build_mismatch() {
        assert!(daemon_requires_restart(0, Some("0.0.0"), None));
        assert!(daemon_requires_restart(
            mxr_protocol::IPC_PROTOCOL_VERSION,
            Some(env!("CARGO_PKG_VERSION")),
            Some("other-build"),
        ));
        assert!(!daemon_requires_restart(
            mxr_protocol::IPC_PROTOCOL_VERSION,
            Some(env!("CARGO_PKG_VERSION")),
            Some(current_build_id().as_str()),
        ));
    }

    #[tokio::test]
    async fn daemon_status_probe_requires_an_actual_response() {
        let unready_socket_path = std::path::PathBuf::from(format!(
            "/tmp/mxr-unready-{}.sock",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_file(&unready_socket_path);
        let _listener = UnixListener::bind(&unready_socket_path).expect("bind unready socket");

        assert!(
            !daemon_responds_to_status(&unready_socket_path, Duration::from_millis(50)).await,
            "bound socket without an accept loop should not count as ready"
        );
        let _ = std::fs::remove_file(&unready_socket_path);

        let ready_socket_path = std::path::PathBuf::from(format!(
            "/tmp/mxr-ready-{}.sock",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_file(&ready_socket_path);
        let listener = UnixListener::bind(&ready_socket_path).expect("bind ready socket");

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut framed = Framed::new(stream, IpcCodec::new());
            crate::test_fixtures::accept_client_declaration(
                &mut framed,
                mxr_protocol::ClientKind::Cli,
            )
            .await;
            if let Some(Ok(message)) = framed.next().await {
                framed
                    .send(IpcMessage {
                        expected_workspace: None,
                        id: message.id,
                        source: ::mxr_protocol::ClientKind::default(),
                        payload: IpcPayload::Response(Response::Ok {
                            data: ResponseData::Status {
                                recovery_supported: false,
                                recovery: None,
                                workspace_owner_supported: false,
                                draft_revision_supported: true,
                                send_outcome_supported: true,
                                archive_recovery_supported: true,
                                attachment_transfer_supported: true,
                                draft_attachment_upload_supported: true,
                                uptime_secs: 1,
                                accounts: vec!["personal".to_string()],
                                total_messages: 1,
                                daemon_pid: Some(42),
                                sync_statuses: Vec::new(),
                                protocol_version: IPC_PROTOCOL_VERSION,
                                daemon_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                                daemon_build_id: Some("test-build".to_string()),
                                repair_required: false,
                                semantic_runtime: None,
                                feature_health: None,
                                degraded: false,
                            },
                        }),
                    })
                    .await
                    .expect("send status");
            }
        });

        assert!(daemon_responds_to_status(&ready_socket_path, Duration::from_secs(1)).await);
        server.await.expect("join status server");
        let _ = std::fs::remove_file(&ready_socket_path);
    }

    #[test]
    fn supervised_drain_guard_evaluates_active_and_stale_markers() {
        let active = mxr_config::HostingDrainMarker {
            version: 1,
            pid: 4242,
            token: "tok-1".into(),
            deadline_at: 200,
            reason: "hosting_stop".into(),
        };
        let reason = super::supervised_hosting_drain_reason(true, Some(&active), 100, |_| true)
            .expect("active drain marker must block autostart");
        assert!(reason.contains("hosting_stop"), "{reason}");
        assert!(reason.contains("4242"), "{reason}");

        assert!(
            super::supervised_hosting_drain_reason(false, Some(&active), 100, |_| true).is_none()
        );
        assert!(
            super::supervised_hosting_drain_reason(true, Some(&active), 200, |_| true).is_none()
        );
        assert!(
            super::supervised_hosting_drain_reason(true, Some(&active), 100, |_| false).is_none()
        );
        assert!(super::supervised_hosting_drain_reason(true, None, 100, |_| true).is_none());
    }

    #[test]
    fn supervised_drain_child_refuses_to_autostart_daemon() {
        let Ok(socket) = std::env::var("MXR_TEST_SUPERVISED_DRAIN_SOCKET") else {
            return;
        };
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::ensure_daemon_running())
            .expect_err("autostart must fail while supervised hosting is draining");
        let message = error.to_string();
        assert!(
            message.contains("Supervised hosting is actively draining"),
            "{message}"
        );
        assert!(
            message.contains("refusing to autostart an unsupervised local daemon"),
            "{message}"
        );
        assert!(!std::path::Path::new(&socket).exists());
    }

    #[test]
    fn local_cli_autostart_refuses_to_spawn_during_supervised_hosting_drain() {
        let directory = tempfile::tempdir().unwrap();
        let config_dir = directory.path().join("config");
        let data_dir = directory.path().join("data");
        let socket = directory.path().join("should-not-spawn.sock");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        let hosting_json = serde_json::json!({
            "version": 1,
            "executable": "/bin/mxr",
            "config_dir": config_dir,
            "data_dir": data_dir,
            "socket": socket,
            "instance": "fixture",
            "public_origin": "https://fixture.ts.net",
            "listen": "127.0.0.1:18741",
            "workspace": {
                "workspace_id": "w",
                "recovery_generation": "g"
            },
            "enabled": true,
            "daemon_enabled": true,
            "mapping_installed": true,
            "service_installed": true
        });
        std::fs::write(
            config_dir.join("hosting.json"),
            serde_json::to_vec(&hosting_json).unwrap(),
        )
        .unwrap();

        let _guard = mxr_config::begin_hosting_drain_at(
            &config_dir.join("hosting-drain.json"),
            &config_dir.join("hosting-startup.lock"),
            "hosting_stop",
            30,
        )
        .unwrap();

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "server::tests::supervised_drain_child_refuses_to_autostart_daemon",
                "--exact",
            ])
            .env("MXR_CONFIG_DIR", &config_dir)
            .env("MXR_DATA_DIR", &data_dir)
            .env("MXR_SOCKET_PATH", &socket)
            .env("MXR_TEST_SUPERVISED_DRAIN_SOCKET", &socket)
            .env_remove("MXR_DAEMON_AUTOSTART")
            .env_remove("MXR_DAEMON_ADDR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!socket.exists());
    }
}
