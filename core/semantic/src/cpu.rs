#[cfg(feature = "local")]
use anyhow::{anyhow, Result};
#[cfg(feature = "local")]
use rayon::prelude::*;
#[cfg(feature = "local")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "local")]
use tokio::sync::oneshot;

#[cfg(feature = "local")]
const MAX_SEMANTIC_CPU_THREADS: usize = 4;

#[cfg(feature = "local")]
const INLINE_THRESHOLD: usize = 2;

#[cfg(feature = "local")]
#[derive(Clone)]
pub(crate) struct CpuExecutor {
    pool: Arc<Mutex<Option<Arc<rayon::ThreadPool>>>>,
}

#[cfg(feature = "local")]
impl CpuExecutor {
    pub(crate) fn new() -> Self {
        Self {
            pool: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn release(&self) {
        if let Ok(mut guard) = self.pool.lock() {
            *guard = None;
        }
    }

    fn get_or_init_pool(&self) -> Option<Arc<rayon::ThreadPool>> {
        let mut guard = self.pool.lock().ok()?;
        if let Some(pool) = guard.as_ref() {
            return Some(Arc::clone(pool));
        }
        let thread_count = std::thread::available_parallelism().map_or(2, |parallelism| {
            parallelism.get().clamp(2, MAX_SEMANTIC_CPU_THREADS)
        });
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(thread_count)
            .thread_name(|index| format!("mxr-semantic-cpu-{index}"))
            .build()
            .map(Arc::new)
            .map_err(|error| {
                tracing::warn!("failed to start semantic cpu executor: {error}");
                error
            })
            .ok();
        if let Some(built) = &pool {
            *guard = Some(Arc::clone(built));
        }
        pool
    }

    pub(crate) async fn map<T, R, F>(&self, items: Vec<T>, work: F) -> Result<Vec<R>>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: Fn(T) -> Result<R> + Send + Sync + 'static,
    {
        if items.is_empty() {
            return Ok(Vec::new());
        }

        if items.len() <= INLINE_THRESHOLD {
            return tokio::task::spawn_blocking(move || {
                items.into_iter().map(work).collect::<Result<Vec<_>>>()
            })
            .await
            .map_err(|error| anyhow!("semantic inline cpu task failed: {error}"))?;
        }

        let Some(pool) = self.get_or_init_pool() else {
            return items
                .into_iter()
                .map(|item| self.run_inline(&work, item))
                .collect();
        };

        let (tx, rx) = oneshot::channel();
        let work = Arc::new(work);
        pool.spawn_fifo(move || {
            let results = items
                .into_par_iter()
                .map(|item| work(item))
                .collect::<Vec<_>>();
            let _ = tx.send(results.into_iter().collect());
        });

        rx.await
            .map_err(|_| anyhow!("semantic cpu executor stopped before finishing work"))?
    }

    fn run_inline<T, R, F>(&self, work: &F, item: T) -> Result<R>
    where
        F: Fn(T) -> Result<R>,
    {
        work(item)
    }
}
