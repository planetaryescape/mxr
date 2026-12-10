use std::process::Command;

pub trait ProcessControl: Send + Sync {
    fn name(&self) -> &'static str;
    fn current_user_id(&self) -> Option<u32>;
    fn process_is_alive(&self, pid: u32) -> bool;
    fn process_owner_uid(&self, pid: u32) -> Option<u32>;
    fn process_command(&self, pid: u32) -> Option<String>;
    fn process_start_time(&self, pid: u32) -> Option<String>;
    fn terminate_process(&self, pid: u32, force: bool) -> anyhow::Result<()>;
    fn configure_detached(&self, command: &mut Command);
    fn port_owner_description(&self, port: u16) -> Option<String>;
}

#[cfg(unix)]
pub struct UnixProcessControl;

#[cfg(unix)]
impl ProcessControl for UnixProcessControl {
    fn name(&self) -> &'static str {
        "unix-posix-process"
    }

    fn current_user_id(&self) -> Option<u32> {
        Some(nix::unistd::Uid::current().as_raw())
    }

    fn process_is_alive(&self, pid: u32) -> bool {
        use nix::errno::Errno;
        use nix::sys::signal::kill;
        use nix::unistd::Pid;

        let Ok(raw_pid) = i32::try_from(pid) else {
            return false;
        };
        if raw_pid <= 0 {
            return false;
        }
        match kill(Pid::from_raw(raw_pid), None) {
            Ok(()) | Err(Errno::EPERM) => true,
            Err(Errno::ESRCH) => false,
            Err(_) => false,
        }
    }

    fn process_owner_uid(&self, pid: u32) -> Option<u32> {
        let output = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "uid="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8_lossy(&output.stdout).trim().parse().ok()
    }

    fn process_command(&self, pid: u32) -> Option<String> {
        let output = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let command = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if command.is_empty() {
            None
        } else {
            Some(command)
        }
    }

    fn process_start_time(&self, pid: u32) -> Option<String> {
        let output = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "lstart="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let started = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if started.is_empty() {
            None
        } else {
            Some(started)
        }
    }

    fn terminate_process(&self, pid: u32, force: bool) -> anyhow::Result<()> {
        use nix::errno::Errno;
        use nix::sys::signal::{kill, Signal};
        use nix::unistd::Pid;

        let raw_pid = i32::try_from(pid)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| anyhow::anyhow!("refusing to signal invalid pid {pid}"))?;
        let signal = if force {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        };
        match kill(Pid::from_raw(raw_pid), Some(signal)) {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(error) => Err(anyhow::anyhow!(
                "failed to send {signal:?} to process pid {pid}: {error}"
            )),
        }
    }

    fn configure_detached(&self, command: &mut Command) {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    fn port_owner_description(&self, port: u16) -> Option<String> {
        lsof_port_owner(port).or_else(|| ss_port_owner(port))
    }
}

#[cfg(unix)]
fn lsof_port_owner(port: u16) -> Option<String> {
    let output = Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().skip(1).find_map(|line| {
        let mut parts = line.split_whitespace();
        let command = parts.next()?;
        let pid = parts.next()?;
        Some(format!("{command} (pid {pid})"))
    })
}

#[cfg(unix)]
fn ss_port_owner(port: u16) -> Option<String> {
    let output = Command::new("ss")
        .args(["-ltnp", &format!("sport = :{port}")])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .skip(1)
        .find(|line| line.contains(&format!(":{port}")))
        .map(|line| line.trim().to_string())
}

#[cfg(not(unix))]
pub struct FallbackProcessControl;

#[cfg(not(unix))]
impl ProcessControl for FallbackProcessControl {
    fn name(&self) -> &'static str {
        "fallback-unsupported"
    }

    fn current_user_id(&self) -> Option<u32> {
        None
    }

    fn process_is_alive(&self, _pid: u32) -> bool {
        false
    }

    fn process_owner_uid(&self, _pid: u32) -> Option<u32> {
        None
    }

    fn process_command(&self, _pid: u32) -> Option<String> {
        None
    }

    fn process_start_time(&self, _pid: u32) -> Option<String> {
        None
    }

    fn terminate_process(&self, pid: u32, _force: bool) -> anyhow::Result<()> {
        anyhow::bail!("process control is not implemented on this platform for pid {pid}")
    }

    fn configure_detached(&self, _command: &mut Command) {}

    fn port_owner_description(&self, _port: u16) -> Option<String> {
        None
    }
}

pub fn default_process_control() -> &'static dyn ProcessControl {
    #[cfg(unix)]
    {
        &UnixProcessControl
    }
    #[cfg(not(unix))]
    {
        &FallbackProcessControl
    }
}
