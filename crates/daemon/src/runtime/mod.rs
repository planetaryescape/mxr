mod cli_host;

use std::process::ExitCode;

#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
const CLI_STACK_BYTES: usize = 32 * 1024 * 1024;

const MAX_TOKIO_WORKER_THREADS: usize = 4;
const MAX_TOKIO_BLOCKING_THREADS: usize = 8;
const BLOCKING_THREAD_KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(5);

pub fn main() -> anyhow::Result<ExitCode> {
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
                .thread_keep_alive(BLOCKING_THREAD_KEEP_ALIVE)
                .thread_stack_size(WORKER_STACK_BYTES)
                .build()?
                .block_on(mxr_cli::run_cli(cli_args, &cli_host::LibraryHost))
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    mxr_cli::cli_error::exit_result(result, || mxr_cli::cli_error::json_output_requested(&args))
}
