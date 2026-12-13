use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ServiceOwner {
    SystemdUser { unit: String },
    SystemdSystem { unit: String },
    Launchd { label: String },
}

impl ServiceOwner {
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::SystemdUser { unit } => format!("systemd user unit {unit}"),
            Self::SystemdSystem { unit } => format!("systemd unit {unit}"),
            Self::Launchd { label } => format!("launchd job {label}"),
        }
    }

    pub(crate) fn restart(&self) -> anyhow::Result<()> {
        let (program, args) = match self {
            Self::SystemdUser { unit } => (
                "systemctl",
                vec!["--user".to_string(), "restart".to_string(), unit.clone()],
            ),
            Self::SystemdSystem { unit } => {
                anyhow::bail!("a system unit needs root; run `sudo systemctl restart {unit}`")
            }
            Self::Launchd { label } => (
                "launchctl",
                vec![
                    "kickstart".to_string(),
                    "-k".to_string(),
                    launchd_target(label),
                ],
            ),
        };
        let output = Command::new(program).args(&args).output()?;
        if output.status.success() {
            return Ok(());
        }
        anyhow::bail!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
}

pub(crate) fn service_owning(pid: u32) -> Option<ServiceOwner> {
    if cfg!(target_os = "linux") {
        systemd_owner(pid)
    } else if cfg!(target_os = "macos") {
        launchd_owner(pid)
    } else {
        None
    }
}

pub(crate) fn service_restart_runs(pid: u32, current_exe: &Path) -> Option<bool> {
    let words = mxr_client::process_probe::command_words(pid)?;
    let program = Path::new(words.first()?);
    if !program.is_absolute() {
        return None;
    }
    let service_binary = std::fs::canonicalize(program).ok()?;
    let current_binary = std::fs::canonicalize(current_exe).ok()?;
    Some(
        service_binary == current_binary
            || current_launcher(&current_binary).as_ref() == Some(&service_binary),
    )
}

pub(crate) fn current_launcher(exe: &Path) -> Option<PathBuf> {
    let command = PathBuf::from(std::env::args_os().next()?);
    (cfg!(target_os = "linux") && is_split_launcher(&command, exe)).then_some(command)
}

fn is_split_launcher(command: &Path, exe: &Path) -> bool {
    exe.file_name().is_some_and(|name| name == "mxr-runtime")
        && command == exe.with_file_name("mxr")
}

fn systemd_owner(pid: u32) -> Option<ServiceOwner> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let owner = systemd_unit_from_cgroup(&cgroup)?;
    let is_service = match std::fs::read(format!("/proc/{pid}/environ")) {
        Ok(environ) => exec_started_by_systemd(&environ, pid),
        Err(_) => systemd_main_pid(&owner) == Some(pid),
    };
    is_service.then_some(owner)
}

fn systemd_main_pid(owner: &ServiceOwner) -> Option<u32> {
    let mut command = Command::new("systemctl");
    let unit = match owner {
        ServiceOwner::SystemdUser { unit } => {
            command.arg("--user");
            unit
        }
        ServiceOwner::SystemdSystem { unit } => unit,
        ServiceOwner::Launchd { .. } => return None,
    };
    let output = command
        .args(["show", "--property=MainPID", "--value", unit])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

fn exec_started_by_systemd(environ: &[u8], pid: u32) -> bool {
    let mut exec_pid = None;
    for entry in environ.split(|byte| *byte == 0) {
        if entry.starts_with(b"MXR_DAEMON_CLIENT_AUTOSTART=") {
            return false;
        }
        if let Some(value) = entry.strip_prefix(b"SYSTEMD_EXEC_PID=") {
            exec_pid = std::str::from_utf8(value)
                .ok()
                .and_then(|value| value.parse::<u32>().ok());
        }
    }
    exec_pid == Some(pid)
}

fn systemd_unit_from_cgroup(cgroup: &str) -> Option<ServiceOwner> {
    cgroup.lines().find_map(|line| {
        let path = line.splitn(3, ':').nth(2)?;
        let unit = path.rsplit('/').next()?;
        if !unit.ends_with(".service") {
            return None;
        }
        let unit = unit.to_string();
        let under_user_manager = path
            .split('/')
            .any(|part| part.starts_with("user@") && part.ends_with(".service"));
        Some(if under_user_manager {
            ServiceOwner::SystemdUser { unit }
        } else {
            ServiceOwner::SystemdSystem { unit }
        })
    })
}

fn launchd_owner(pid: u32) -> Option<ServiceOwner> {
    let output = Command::new("launchctl").arg("list").output().ok()?;
    if !output.status.success() {
        return None;
    }
    launchd_label_for_pid(&String::from_utf8_lossy(&output.stdout), pid)
        .map(|label| ServiceOwner::Launchd { label })
}

fn launchd_label_for_pid(list: &str, pid: u32) -> Option<String> {
    list.lines().skip(1).find_map(|line| {
        let mut fields = line.split('\t');
        let job_pid = fields.next()?.trim().parse::<u32>().ok()?;
        let _last_exit = fields.next()?;
        let label = fields.next()?.trim();
        (job_pid == pid && !label.is_empty()).then(|| label.to_string())
    })
}

fn launchd_target(label: &str) -> String {
    let uid = nix::unistd::getuid().as_raw();
    let gui = format!("gui/{uid}/{label}");
    let gui_loaded = Command::new("launchctl")
        .args(["print", &gui])
        .output()
        .is_ok_and(|output| output.status.success());
    if gui_loaded {
        gui
    } else {
        format!("user/{uid}/{label}")
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::unwrap_used, reason = "the test binary always has a path")]
    use super::*;

    #[test]
    fn only_the_process_systemd_exec_started_counts_as_the_service() {
        let service = b"PATH=/bin\0SYSTEMD_EXEC_PID=4242\0INVOCATION_ID=abc\0";
        let shell_child = b"SYSTEMD_EXEC_PID=100\0INVOCATION_ID=abc\0";
        let client_spawned = b"SYSTEMD_EXEC_PID=4242\0MXR_DAEMON_CLIENT_AUTOSTART=1\0";

        assert!(exec_started_by_systemd(service, 4242));
        assert!(!exec_started_by_systemd(shell_child, 4242));
        assert!(!exec_started_by_systemd(client_spawned, 4242));
        assert!(!exec_started_by_systemd(b"PATH=/bin\0", 4242));
    }

    #[test]
    fn cgroup_names_the_unit_and_its_manager() {
        assert_eq!(
            systemd_unit_from_cgroup(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/mxr-daemon.service\n"
            ),
            Some(ServiceOwner::SystemdUser {
                unit: "mxr-daemon.service".into()
            })
        );
        assert_eq!(
            systemd_unit_from_cgroup("0::/system.slice/mxr.service\n"),
            Some(ServiceOwner::SystemdSystem {
                unit: "mxr.service".into()
            })
        );
        assert_eq!(
            systemd_unit_from_cgroup(
                "12:pids:/user.slice\n1:name=systemd:/user.slice/user-1000.slice/user@1000.service/mxr.service\n0::/\n"
            ),
            Some(ServiceOwner::SystemdUser {
                unit: "mxr.service".into()
            })
        );
        assert_eq!(
            systemd_unit_from_cgroup(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-term.scope\n"
            ),
            None
        );
    }

    #[test]
    fn launchctl_list_maps_a_running_pid_to_its_label() {
        let list = "PID\tStatus\tLabel\n-\t0\tsh.mxr.gateway.idle\n83611\t0\tsh.mxr.daemon\n512\t-9\tcom.example.other\n";

        assert_eq!(
            launchd_label_for_pid(list, 83611),
            Some("sh.mxr.daemon".into())
        );
        assert_eq!(launchd_label_for_pid(list, 9999), None);
    }

    #[test]
    fn the_runtime_only_recognizes_its_own_launcher() {
        let runtime = Path::new("/opt/bin/mxr-runtime");
        let launcher = Path::new("/opt/bin/mxr");
        assert!(is_split_launcher(launcher, runtime));
        assert!(!is_split_launcher(Path::new("/other/bin/mxr"), runtime));
        assert!(!is_split_launcher(Path::new("mxr"), runtime));
        assert!(!is_split_launcher(launcher, Path::new("/opt/bin/other")));
        assert!(!is_split_launcher(runtime, runtime));
    }

    #[test]
    fn a_service_whose_command_resolves_to_this_binary_will_run_it() {
        let current = std::env::current_exe().unwrap();

        assert_eq!(
            service_restart_runs(std::process::id(), &current),
            Some(true)
        );
        assert_eq!(
            service_restart_runs(std::process::id(), Path::new("/bin/sh")),
            Some(false)
        );
    }
}
