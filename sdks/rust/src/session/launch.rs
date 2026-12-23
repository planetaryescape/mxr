use super::Link;
use crate::connection::{
    daemon_autostart_disabled_message, daemon_autostart_enabled, ClientError, IpcConnection,
};
use crate::error::Error;
use crate::TransportAddr;
use mxr_protocol::Request;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::time::{sleep, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(5);
const START_POLL: Duration = Duration::from_millis(100);

/// What to do when no local daemon runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Launch {
    /// Report that there is no daemon.
    #[default]
    Never,
    /// Run `<program> daemon`, where the program is an mxr binary.
    Program(PathBuf),
    /// Run this same program with the argument `daemon`. Only for mxr itself.
    /// A daemon under a service manager must then be the same build.
    ThisProgram,
}

impl Launch {
    fn program(&self) -> Result<Option<PathBuf>, Error> {
        match self {
            Self::Never => Ok(None),
            Self::Program(program) => Ok(Some(program.clone())),
            Self::ThisProgram => std::env::current_exe()
                .map(Some)
                .map_err(|error| Error::local(format!("failed to locate mxr binary: {error}"))),
        }
    }
}

fn no_daemon_runs(error: &ClientError) -> bool {
    matches!(error, ClientError::Connect { source, .. }
        if matches!(source.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound))
}

impl Link {
    /// Connect, starting a local daemon first when that is allowed and needed.
    pub(super) async fn open(&self) -> Result<IpcConnection, Error> {
        let error = match self.connect().await {
            Ok(connection) => return Ok(connection),
            Err(error) => error,
        };
        let Some(socket) = self.daemon.unix_path().filter(|_| no_daemon_runs(&error)) else {
            return Err(error.into());
        };
        if self.selection_changed().await {
            return Err(Error::SelectionChanged);
        }
        let Some(program) = self.launch.program()? else {
            return Err(Error::unavailable(error));
        };
        start(&program, socket)?;
        self.wait_until_ready(socket).await
    }

    async fn wait_until_ready(&self, socket: &Path) -> Result<IpcConnection, Error> {
        let deadline = Instant::now() + START_TIMEOUT;
        let mut last_error = None;
        loop {
            if self.selection_changed().await {
                return Err(Error::SelectionChanged);
            }
            if Instant::now() >= deadline {
                let detail = last_error.map_or_else(
                    || "daemon did not become ready".to_string(),
                    |error: ClientError| error.to_string(),
                );
                return Err(Error::unavailable(format!(
                    "daemon restart did not become ready for {}: {detail}",
                    socket.display()
                )));
            }
            match self.connect().await {
                Ok(mut connection) => match connection.request(Request::GetStatus).await {
                    Ok(_) | Err(ClientError::Daemon { .. }) => return Ok(connection),
                    Err(error) => last_error = Some(error),
                },
                Err(error) => last_error = Some(error),
            }
            sleep(START_POLL).await;
        }
    }
}

fn start(program: &Path, socket: &Path) -> Result<(), Error> {
    if !daemon_autostart_enabled() {
        return Err(Error::unavailable(format!(
            "{} ({})",
            daemon_autostart_disabled_message(),
            socket.display()
        )));
    }
    let mut command = std::process::Command::new(program);
    let inherited = TransportAddr::resolve(mxr_config::socket_path()).map_err(Error::local)?;
    if !matches!(inherited, TransportAddr::Unix(ref path) if path == socket) {
        command
            .env_remove("MXR_DAEMON_ADDR")
            .env("MXR_SOCKET_PATH", socket);
    }
    command
        .arg("daemon")
        .env("MXR_DAEMON_CLIENT_AUTOSTART", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            Error::unavailable(format!(
                "failed to start daemon for {}: {error}",
                socket.display()
            ))
        })?;
    Ok(())
}
