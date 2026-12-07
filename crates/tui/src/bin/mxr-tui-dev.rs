use anyhow::{ensure, Context};
use std::process::ExitCode;

fn main() -> anyhow::Result<ExitCode> {
    if std::env::args_os().nth(1).as_deref() == Some(mxr_html_worker::HELPER_ARG.as_ref()) {
        let mut jobs = mxr_reader::html_jobs();
        jobs.extend(mxr_tui::html_jobs());
        return Ok(mxr_html_worker::run_helper(&jobs));
    }

    for key in ["MXR_CONFIG_DIR", "MXR_DATA_DIR", "MXR_SOCKET_PATH"] {
        ensure!(
            std::env::var_os(key).is_some_and(|value| !value.is_empty()),
            "Set {key} for the running development daemon"
        );
    }
    let socket = std::env::var("MXR_SOCKET_PATH")?;
    mxr_client::enable_standalone_dev_client();
    std::env::set_var("MXR_DAEMON_ADDR", format!("unix://{socket}"));
    std::env::set_var("MXR_DAEMON_AUTOSTART", "off");
    mxr_client::verify_standalone_dev_profile()
        .with_context(|| format!("TUI session on development socket {socket}"))?;
    mxr_html_worker::install_for_current_executable();
    tokio::runtime::Runtime::new()?
        .block_on(mxr_tui::run())
        .with_context(|| format!("TUI session on development socket {socket}"))?;
    Ok(ExitCode::SUCCESS)
}
