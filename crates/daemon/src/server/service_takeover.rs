use super::{live_daemon_pid, send_signal, wait_for_process_exit, VerifiedDaemon};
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
    if daemon.pid == own_pid || !was_started_by_client(daemon.pid) {
        return Ok(());
    }
    stop_client_daemon(&daemon, &owner).await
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
    use super::was_started_by_client;
    use std::process::{Child, Command};

    fn sleeper(client_autostart: bool) -> Child {
        let mut command = Command::new("sleep");
        command.arg("30").env_remove("MXR_DAEMON_CLIENT_AUTOSTART");
        if client_autostart {
            command.env("MXR_DAEMON_CLIENT_AUTOSTART", "1");
        }
        command.spawn().expect("spawn sleep")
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
