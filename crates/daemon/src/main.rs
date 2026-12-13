#[cfg(not(all(feature = "split-runtime", target_os = "linux")))]
mod runtime;

#[cfg(not(all(feature = "split-runtime", target_os = "linux")))]
fn main() -> anyhow::Result<std::process::ExitCode> {
    runtime::main()
}

#[cfg(all(feature = "split-runtime", target_os = "linux"))]
fn main() -> anyhow::Result<std::process::ExitCode> {
    use mxr_cli::cli::{Command as Action, OutputFormat};
    use mxr_cli::{commands, local_read, query};
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let args: Vec<String> = std::env::args().collect();
    let launcher = std::env::current_exe()?;
    let runtime = launcher.with_file_name("mxr-runtime");
    let dispatch = || {
        let error = Command::new(&runtime)
            .arg0(&launcher)
            .args(&args[1..])
            .exec();
        Err(anyhow::anyhow!(
            "Cannot start {}: {error}",
            runtime.display()
        ))
    };
    let local = args.get(1).is_some_and(|arg| arg == "--local-read");
    let mut command = query::parse(&args[1 + usize::from(local)..]);
    let format = match &command {
        Some(Action::Search(args)) => args.format.clone(),
        Some(Action::Count(args)) => args.format.clone(),
        _ => return dispatch(),
    };
    if local {
        local_read::enter(&mut command)?;
    }
    commands::demo::apply_active_environment()?;
    let executor = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let Some(client) = executor.block_on(query::running_client(runtime.clone())) else {
        return dispatch();
    };
    mxr_cli::init_tracing(true)?;
    let command = command.ok_or_else(|| anyhow::anyhow!("Missing command"))?;
    let result = executor.block_on(query::execute(client, command));
    executor.block_on(mxr_client::remote_connection::finish_cleanup());
    mxr_cli::cli_error::exit_result(result, || {
        matches!(
            mxr_cli::output::resolve_format(format),
            OutputFormat::Json | OutputFormat::Jsonl
        )
    })
}
