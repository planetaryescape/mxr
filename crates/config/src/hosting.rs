use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct DesiredState {
    version: u32,
    daemon_enabled: bool,
    #[serde(default)]
    service_installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostingDrainMarker {
    pub version: u32,
    pub pid: u32,
    pub token: String,
    pub deadline_at: i64,
    pub reason: String,
}

#[derive(Debug)]
pub struct HostingDrainGuard {
    path: PathBuf,
    token: String,
    owns_marker: bool,
}

impl Drop for HostingDrainGuard {
    fn drop(&mut self) {
        if !self.owns_marker {
            return;
        }
        if let Ok(Some(marker)) = read_hosting_drain_marker_at(&self.path) {
            if marker.token == self.token {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

pub fn hosting_drain_marker_path() -> PathBuf {
    crate::config_dir().join("hosting-drain.json")
}

pub fn hosting_service_installed() -> io::Result<bool> {
    read_service_installed(&crate::config_dir().join("hosting.json"))
}

fn read_desired_state(path: &Path) -> io::Result<Option<DesiredState>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Hosting desired state must be a regular file",
        ));
    }
    let state: DesiredState = serde_json::from_reader(file).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid hosting desired state; inspect hosting.json before starting a daemon",
        )
    })?;
    if state.version != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported hosting desired-state version",
        ));
    }
    Ok(Some(state))
}

fn read_service_installed(path: &Path) -> io::Result<bool> {
    Ok(read_desired_state(path)?.is_some_and(|state| state.service_installed))
}

pub fn read_hosting_drain_marker() -> io::Result<Option<HostingDrainMarker>> {
    read_hosting_drain_marker_at(&hosting_drain_marker_path())
}

pub fn read_hosting_drain_marker_at(path: &Path) -> io::Result<Option<HostingDrainMarker>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Hosting drain marker must be a regular file",
        ));
    }
    let marker: HostingDrainMarker = serde_json::from_reader(file).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid hosting drain marker; inspect hosting-drain.json before starting a daemon",
        )
    })?;
    if marker.version != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported hosting drain marker version",
        ));
    }
    Ok(Some(marker))
}

pub fn begin_hosting_drain(reason: &str, deadline_secs: u32) -> io::Result<HostingDrainGuard> {
    let lock_path = crate::config_dir().join("hosting-startup.lock");
    begin_hosting_drain_at(
        &hosting_drain_marker_path(),
        &lock_path,
        reason,
        deadline_secs,
    )
}

pub fn begin_hosting_drain_at(
    path: &Path,
    lock_path: &Path,
    reason: &str,
    deadline_secs: u32,
) -> io::Result<HostingDrainGuard> {
    let _lock = lock_startup_at(lock_path)?;
    let now = chrono::Utc::now().timestamp();
    let deadline_at = now.saturating_add(i64::from(deadline_secs.max(1)));
    let pid = std::process::id();
    if let Ok(Some(existing)) = read_hosting_drain_marker_at(path) {
        if existing.pid != pid && existing.deadline_at >= deadline_at {
            return Ok(HostingDrainGuard {
                path: path.to_path_buf(),
                token: String::new(),
                owns_marker: false,
            });
        }
    }
    let token = uuid::Uuid::new_v4().to_string();
    let marker = HostingDrainMarker {
        version: 1,
        pid,
        token: token.clone(),
        deadline_at,
        reason: reason.to_string(),
    };
    let bytes = serde_json::to_vec(&marker).map_err(io::Error::other)?;
    super::secret_store::write_secrets_atomic(path, &bytes)?;
    Ok(HostingDrainGuard {
        path: path.to_path_buf(),
        token,
        owns_marker: true,
    })
}

pub fn hosting_daemon_desired_stopped() -> io::Result<bool> {
    read_desired_stopped(&crate::config_dir().join("hosting.json"))
}
fn read_desired_stopped(path: &Path) -> io::Result<bool> {
    Ok(read_desired_state(path)?.is_some_and(|state| !state.daemon_enabled))
}

/// Serialize the brief transition from an initialized daemon to admitting
/// provider work with writes to its desired state. Release before serving.
pub fn lock_hosting_daemon_startup() -> io::Result<std::fs::File> {
    lock_startup_at(&crate::config_dir().join("hosting-startup.lock"))
}
fn lock_startup_at(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Hosting startup gate must be a regular file",
        ));
    }
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "owned state fixtures assert setup and results"
    )]
    use super::*;
    #[test]
    fn unknown_versions_missing_fields_and_invalid_values_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosting.json");
        for invalid in [
            "invalid",
            r#"{"version":2,"daemon_enabled":true}"#,
            r#"{"version":1}"#,
            r#"{"daemon_enabled":true}"#,
            r#"{"version":1,"daemon_enabled":"true"}"#,
        ] {
            std::fs::write(&path, invalid).unwrap();
            assert!(read_desired_stopped(&path).is_err(), "{invalid}");
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(read_desired_stopped(&path).is_err());
    }
    #[test]
    fn stop_commit_wins_before_a_waiting_daemon_can_cross_its_start_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosting.json");
        let lock = dir.path().join("hosting-startup.lock");
        std::fs::write(&path, r#"{"version":1,"daemon_enabled":true}"#).unwrap();
        let operator = lock_startup_at(&lock).unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        let daemon = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            let _startup = lock_startup_at(&lock).unwrap();
            result_tx
                .send(read_desired_stopped(&path).unwrap())
                .unwrap();
        });
        ready_rx.recv().unwrap();
        assert!(result_rx.try_recv().is_err());
        std::fs::write(
            dir.path().join("hosting.json"),
            r#"{"version":1,"daemon_enabled":false}"#,
        )
        .unwrap();
        drop(operator);
        assert!(result_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap());
        daemon.join().unwrap();
    }

    #[test]
    fn drain_guard_writes_private_marker_and_clears_only_matching_token() {
        let dir = tempfile::tempdir().unwrap();
        let marker_path = dir.path().join("hosting-drain.json");
        let lock_path = dir.path().join("hosting-startup.lock");
        let hosting_path = dir.path().join("hosting.json");

        assert!(!read_service_installed(&hosting_path).unwrap());
        std::fs::write(
            &hosting_path,
            r#"{"version":1,"daemon_enabled":true,"service_installed":true}"#,
        )
        .unwrap();
        assert!(read_service_installed(&hosting_path).unwrap());

        let guard = begin_hosting_drain_at(&marker_path, &lock_path, "hosting_stop", 30).unwrap();
        let read = read_hosting_drain_marker_at(&marker_path).unwrap().unwrap();
        assert_eq!(read.version, 1);
        assert_eq!(read.pid, std::process::id());
        assert_eq!(read.reason, "hosting_stop");
        assert!(read.deadline_at > chrono::Utc::now().timestamp());

        drop(guard);
        assert!(read_hosting_drain_marker_at(&marker_path)
            .unwrap()
            .is_none());

        let first = begin_hosting_drain_at(&marker_path, &lock_path, "first", 30).unwrap();
        let second = begin_hosting_drain_at(&marker_path, &lock_path, "second", 60).unwrap();
        drop(first);
        let remaining = read_hosting_drain_marker_at(&marker_path).unwrap().unwrap();
        assert_eq!(remaining.reason, "second");
        drop(second);
        assert!(read_hosting_drain_marker_at(&marker_path)
            .unwrap()
            .is_none());
    }
}
