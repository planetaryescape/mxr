use anyhow::{ensure, Context};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn resolve_absolute_dir(key: &str) -> anyhow::Result<PathBuf> {
    let raw = std::env::var(key)
        .with_context(|| format!("Set {key} for the running development daemon"))?;
    ensure!(
        !raw.is_empty(),
        "Set {key} for the running development daemon"
    );
    let path = Path::new(&raw);
    ensure!(
        path.is_absolute(),
        "{key} must be an absolute path for the isolated development profile"
    );
    std::fs::canonicalize(path)
        .with_context(|| format!("{key} must point to an existing directory: {raw}"))
}

fn resolve_absolute_socket(key: &str) -> anyhow::Result<PathBuf> {
    let raw = std::env::var(key)
        .with_context(|| format!("Set {key} for the running development daemon"))?;
    ensure!(
        !raw.is_empty(),
        "Set {key} for the running development daemon"
    );
    let path = Path::new(&raw);
    ensure!(
        path.is_absolute(),
        "{key} must be an absolute path for the isolated development profile"
    );
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            return Ok(canon_parent.join(name));
        }
    }
    Ok(path.to_path_buf())
}

fn main() -> anyhow::Result<ExitCode> {
    if std::env::args_os().nth(1).as_deref() == Some(mxr_html_worker::HELPER_ARG.as_ref()) {
        let mut jobs = mxr_reader::html_jobs();
        jobs.extend(mxr_tui::html_jobs());
        return Ok(mxr_html_worker::run_helper(&jobs));
    }

    let config_dir = resolve_absolute_dir("MXR_CONFIG_DIR")?;
    let data_dir = resolve_absolute_dir("MXR_DATA_DIR")?;
    let socket = resolve_absolute_socket("MXR_SOCKET_PATH")?;
    let socket_display = socket.display().to_string();

    std::env::set_var("MXR_CONFIG_DIR", &config_dir);
    std::env::set_var("MXR_DATA_DIR", &data_dir);
    std::env::set_var("MXR_SOCKET_PATH", &socket);
    mxr_client::enable_standalone_dev_client();
    std::env::set_var("MXR_DAEMON_ADDR", format!("unix://{socket_display}"));
    std::env::set_var("MXR_DAEMON_AUTOSTART", "off");
    mxr_client::verify_standalone_dev_profile()
        .with_context(|| format!("TUI session on development socket {socket_display}"))?;
    mxr_html_worker::install_for_current_executable();
    tokio::runtime::Runtime::new()?
        .block_on(mxr_tui::run())
        .with_context(|| format!("TUI session on development socket {socket_display}"))?;
    Ok(ExitCode::SUCCESS)
}
