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
pub(crate) async fn take_over_from_client_daemon() -> anyhow::Result<()> {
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
    mxr_client::process_probe::environment(pid).is_some_and(|environment| {
        mxr_client::process_probe::environment_value(&environment, "MXR_DAEMON_CLIENT_AUTOSTART")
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
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, Command, Stdio};

    fn identity(pid: u32, started_at: &str) -> DaemonIdentity {
        DaemonIdentity {
            pid,
            started_at: started_at.into(),
            exe: String::new(),
            instance: "mxr".into(),
            config_dir: "/config".into(),
            data_dir: "/data".into(),
            fake_only_accounts: false,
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

    const SLEEPER_ENV: &str = "MXR_TEST_SERVICE_TAKEOVER_SLEEP";
    const SLEEPER_READY: &str = "MXR_TEST_SLEEPER_READY";

    #[test]
    fn client_started_sleeper_helper() {
        if std::env::var_os(SLEEPER_ENV).is_none() {
            return;
        }
        println!("\n{SLEEPER_READY}");
        let _ = std::io::stdout().flush();
        let mut buf = [0u8; 1];
        let _ = std::io::stdin().read(&mut buf);
    }

    struct Sleeper(Child);

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn sleeper(client_autostart: bool) -> Sleeper {
        let exe = std::env::current_exe().expect("current test binary");
        let mut command = Command::new(exe);
        command
            .args([
                "server::service_takeover::tests::client_started_sleeper_helper",
                "--exact",
                "--nocapture",
            ])
            .env(SLEEPER_ENV, "1")
            .env_remove("MXR_DAEMON_CLIENT_AUTOSTART")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if client_autostart {
            command.env("MXR_DAEMON_CLIENT_AUTOSTART", "1");
        }
        let mut sleeper = Sleeper(command.spawn().expect("spawn test helper"));
        let stdout = sleeper.0.stdout.take().expect("helper stdout");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let mut seen = Vec::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(Err(seen));
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed == SLEEPER_READY {
                            let _ = tx.send(Ok(()));
                            break;
                        }
                        seen.push(trimmed.to_string());
                    }
                }
            }
        });
        match rx.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(Ok(())) => sleeper,
            Ok(Err(seen)) => {
                panic!(
                    "helper pid {} exited before signalling readiness (saw {seen:?})",
                    sleeper.0.id()
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!(
                    "helper pid {} did not signal readiness within 15 s",
                    sleeper.0.id()
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                panic!(
                    "helper pid {} reader disconnected before signalling readiness",
                    sleeper.0.id()
                );
            }
        }
    }

    #[test]
    fn only_a_client_started_process_counts_as_client_started() {
        let client = sleeper(true);
        let service = sleeper(false);
        assert!(was_started_by_client(client.0.id()));
        assert!(!was_started_by_client(service.0.id()));
    }
}
