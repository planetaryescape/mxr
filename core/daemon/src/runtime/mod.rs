mod cli_host;

use std::future::Future;
use std::process::ExitCode;

#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
const CLI_STACK_BYTES: usize = 32 * 1024 * 1024;

const MAX_TOKIO_WORKER_THREADS: usize = 4;
const MAX_TOKIO_BLOCKING_THREADS: usize = 8;
const BLOCKING_THREAD_KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(5);
const BLOCKING_WORK_EXIT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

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
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(worker_threads)
                .max_blocking_threads(MAX_TOKIO_BLOCKING_THREADS)
                .thread_keep_alive(BLOCKING_THREAD_KEEP_ALIVE)
                .thread_stack_size(WORKER_STACK_BYTES)
                .build()?;
            run_to_exit(runtime, mxr_cli::run_cli(cli_args, &cli_host::LibraryHost))
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    mxr_cli::cli_error::exit_result(result, || mxr_cli::cli_error::json_output_requested(&args))
}

fn run_to_exit<F: Future>(runtime: tokio::runtime::Runtime, work: F) -> F::Output {
    let output = runtime.block_on(work);
    runtime.shutdown_timeout(BLOCKING_WORK_EXIT_GRACE);
    output
}

#[cfg(test)]
mod tests {
    use super::run_to_exit;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime")
    }

    #[test]
    fn exit_does_not_wait_for_a_blocking_call_that_outlasts_the_grace() {
        let (_keep_blocked, blocked) = mpsc::channel::<()>();
        let (started, has_started) = tokio::sync::oneshot::channel();
        let begun = Instant::now();

        let output = run_to_exit(runtime(), async move {
            tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                let _ = blocked.recv_timeout(Duration::from_secs(30));
            });
            has_started.await.expect("blocking call started");
            7
        });

        assert_eq!(output, 7);
        assert!(
            begun.elapsed() < Duration::from_secs(15),
            "exit waited {:?} for a blocking call",
            begun.elapsed()
        );
    }

    #[test]
    fn exit_lets_a_short_blocking_call_finish() {
        let (finished, has_finished) = mpsc::channel();
        let (started, has_started) = tokio::sync::oneshot::channel();

        run_to_exit(runtime(), async move {
            tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                std::thread::sleep(Duration::from_millis(50));
                let _ = finished.send(());
            });
            has_started.await.expect("blocking call started");
        });

        has_finished
            .try_recv()
            .expect("the short call finished before exit");
    }
}
