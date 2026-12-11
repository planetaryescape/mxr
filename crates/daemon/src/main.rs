mod cli_host;

use mxr_cli::cli_error::{json_output_requested, CliError};
use std::process::ExitCode;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[cfg(debug_assertions)]
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
#[cfg(not(debug_assertions))]
const WORKER_STACK_BYTES: usize = 2 * 1024 * 1024;

#[cfg(debug_assertions)]
const CLI_STACK_BYTES: usize = 32 * 1024 * 1024;
#[cfg(not(debug_assertions))]
const CLI_STACK_BYTES: usize = 4 * 1024 * 1024;

const MAX_TOKIO_WORKER_THREADS: usize = 4;
const MAX_TOKIO_BLOCKING_THREADS: usize = 16;

fn main() -> anyhow::Result<ExitCode> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(mxr::html_helper::HELPER_ARG) {
        return Ok(mxr::html_helper::run_helper());
    }
    mxr::html_helper::install();
    let cli_args = args.clone();
    let worker_threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get().clamp(2, MAX_TOKIO_WORKER_THREADS));
    let result = std::thread::Builder::new()
        .name("main".to_string())
        .stack_size(CLI_STACK_BYTES)
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(worker_threads)
                .max_blocking_threads(MAX_TOKIO_BLOCKING_THREADS)
                .thread_stack_size(WORKER_STACK_BYTES)
                .build()?
                .block_on(mxr_cli::run_cli(cli_args, &cli_host::LibraryHost))
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    let Err(error) = result else {
        return Ok(ExitCode::SUCCESS);
    };
    let Some(typed) = CliError::find(&error) else {
        return Err(error);
    };
    eprintln!("Error: {error:?}");
    if json_output_requested(&args) {
        eprintln!("{}", typed.json_line());
    }
    std::process::exit(i32::from(typed.exit_code()));
}
