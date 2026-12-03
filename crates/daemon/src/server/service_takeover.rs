use super::{
    live_daemon_pid, read_daemon_identity_file, send_signal, wait_for_process_exit, DaemonIdentity,
    VerifiedDaemon,
};
use crate::service_manager::{service_owning, ServiceOwner};
use nix::sys::signal::Signal;
use std::time::Duration;

const CLIENT_DAEMON_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const CLIENT_DAEMON_KILL_TIMEOUT: Duration = Duration::from_secs(2);

/// Stop a daemon that a client started while this service-owned daemon was
/// down, so the service daemon can take the socket and the search index.
pub(super) async fn take_over_from_client_daemon() -> anyhow::Result<()> {
    let own_pid = std::process::id();
    let Some(owner) = service_owning(own_pid) else {
        return Ok(());
    };
    let Some(daemon) = live_daemon_pid() else {
        return Ok(());
    };
    let proven_ours = read_daemon_identity_file().is_some_and(|identity| {
        identity_names_daemon(&identity, &daemon, identity.describes_our_profile())
    });
    if daemon.pid == own_pid || !proven_ours || !was_started_by_client(daemon.pid) {
        return Ok(());
    }
    stop_client_daemon(&daemon, &owner).await
}

/// The identity record proves the daemon serves this profile only when it
/// names the same pid and the same start time as the process just verified.
fn identity_names_daemon(
    identity: &DaemonIdentity,
    daemon: &VerifiedDaemon,
    profile_matches: bool,
) -> bool {
    profile_matches
        && identity.pid == daemon.pid
        && daemon.started_at.as_deref() == Some(identity.started_at.as_str())
}

fn was_started_by_client(pid: u32) -> bool {
    crate::process_probe::environment(pid).is_some_and(|environment| {
        crate::process_probe::environment_value(&environment, "MXR_DAEMON_CLIENT_AUTOSTART")
            .is_some()
    })
}

async fn stop_client_daemon(daemon: &VerifiedDaemon, owner: &ServiceOwner) -> anyhow::Result<()> {
    if !daemon.is_unchanged() {
        return Ok(());
    }
    tracing::warn!(
        pid = daemon.pid,
        service = %owner.describe(),
        "stopping a client-started daemon so the service daemon can start"
    );
    send_signal(daemon.pid, Signal::SIGTERM)?;
    if wait_for_process_exit(daemon.pid, CLIENT_DAEMON_EXIT_TIMEOUT).await || !daemon.is_unchanged()
    {
        return Ok(());
    }
    send_signal(daemon.pid, Signal::SIGKILL)?;
    anyhow::ensure!(
        wait_for_process_exit(daemon.pid, CLIENT_DAEMON_KILL_TIMEOUT).await,
        "client-started daemon pid {} did not exit after SIGKILL",
        daemon.pid
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{identity_names_daemon, was_started_by_client};
    use crate::server::{DaemonEvidence, DaemonIdentity, VerifiedDaemon};
    use std::process::{Child, Command};

    fn identity(pid: u32, started_at: &str) -> DaemonIdentity {
        DaemonIdentity {
            pid,
            started_at: started_at.into(),
            exe: String::new(),
            instance: "mxr".into(),
            config_dir: "/config".into(),
            data_dir: "/data".into(),
        }
    }

    fn daemon(pid: u32, started_at: Option<&str>) -> VerifiedDaemon {
        VerifiedDaemon {
            pid,
            evidence: DaemonEvidence::PidFile,
            started_at: started_at.map(Into::into),
        }
    }

    #[test]
    fn only_a_record_naming_the_same_process_and_profile_proves_the_daemon_ours() {
        let record = identity(42, "Thu Dec  3 06:51:01 2026");
        assert!(identity_names_daemon(
            &record,
            &daemon(42, Some("Thu Dec  3 06:51:01 2026")),
            true
        ));
        assert!(!identity_names_daemon(
            &record,
            &daemon(42, Some("Thu Dec  3 06:51:01 2026")),
            false
        ));
        assert!(!identity_names_daemon(
            &record,
            &daemon(43, Some("Thu Dec  3 06:51:01 2026")),
            true
        ));
        assert!(!identity_names_daemon(
            &record,
            &daemon(42, Some("Thu Dec  3 07:00:00 2026")),
            true
        ));
        assert!(!identity_names_daemon(&record, &daemon(42, None), true));
    }

    fn sleeper(client_autostart: bool) -> Child {
        let mut command = Command::new("sleep");
        command.arg("30").env_remove("MXR_DAEMON_CLIENT_AUTOSTART");
        if client_autostart {
            command.env("MXR_DAEMON_CLIENT_AUTOSTART", "1");
        }
        let child = command.spawn().expect("spawn sleep");
        wait_until_exec(child.id());
        child
    }

    /// `spawn` returns before the child execs, and until then its environment
    /// is still the parent's.
    fn wait_until_exec(pid: u32) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let running_sleep = crate::process_probe::command_words(pid)
                .and_then(|words| words.first().cloned())
                .is_some_and(|program| program.ends_with("sleep"));
            if running_sleep {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("sleep pid {pid} did not exec within 5 s");
    }

    #[test]
    fn only_a_client_started_process_counts_as_client_started() {
        let mut client = sleeper(true);
        let mut service = sleeper(false);
        let client_started = was_started_by_client(client.id());
        let service_started = was_started_by_client(service.id());
        let _ = client.kill();
        let _ = service.kill();
        let _ = client.wait();
        let _ = service.wait();
        assert!(client_started);
        assert!(!service_started);
    }
}
