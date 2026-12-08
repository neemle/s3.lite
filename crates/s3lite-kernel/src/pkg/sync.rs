//! pkg shim `sync` (owner: G5) -- pkg/sync
#![warn(unused_must_use)]

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

/// errgroup - pkg/sync/errgroup
///
/// A Group collects the errors of N concurrently running tasks, one slot per task index. `the
/// reference` accepts a future (`async move { .. }`), a plain closure returning `Result<()>` or a
/// closure returning such a future. Must be used inside a tokio runtime.
pub mod errgroup {
    use anyhow::anyhow;
use crate::prelude::{Error, Result};
    use std::future::Future;
    use std::pin::Pin;

    pub struct FutureMarker;
    pub struct ClosureMarker;
    pub struct AsyncClosureMarker;

    /// Anything that can be run by Group::the reference.
    pub trait GroupTask<M>: Send + 'static {
        fn run(self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>>;
    }

    impl<F> GroupTask<FutureMarker> for F
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        fn run(self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>> {
            Box::pin(self)
        }
    }

    impl<F> GroupTask<ClosureMarker> for F
    where
        F: FnOnce() -> Result<()> + Send + 'static,
    {
        fn run(self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>> {
            Box::pin(async move {
                match tokio::task::spawn_blocking(self).await {
                    Ok(result) => result,
                    Err(error) => Err(anyhow!("errgroup: task panicked: {}", error)),
                }
            })
        }
    }

    impl<F, Fut> GroupTask<AsyncClosureMarker> for F
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        fn run(self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>> {
            Box::pin(async move { self().await })
        }
    }

    /// A Group is a collection of tasks (tokio tasks) working on subtasks that are part of the same
    /// overall task. A zero Group is valid and does not cancel on error.
    pub struct Group {
        errs: std::sync::Arc<parking_lot::Mutex<Vec<Option<Error>>>>,
        tasks: parking_lot::Mutex<Vec<tokio::task::JoinHandle<()>>>,
        limiter: Option<std::sync::Arc<tokio::sync::Semaphore>>,
    }

    impl Default for Group {
        fn default() -> Self {
            with_n_errs(0)
        }
    }

    /// WithNErrs returns a new Group with length of errs slice upto nerrs,
    /// upon Wait() errors are returned collected from all tasks.
    pub fn with_n_errs(nerrs: usize) -> Group {
        let mut errors: Vec<Option<Error>> = Vec::with_capacity(nerrs);
        for _ in 0..nerrs {
            errors.push(None);
        }
        Group {
            errs: std::sync::Arc::new(parking_lot::Mutex::new(errors)),
            tasks: parking_lot::Mutex::new(Vec::new()),
            limiter: None,
        }
    }

    impl Group {
        /// WithConcurrency allows to limit the number of concurrent tasks.
        pub fn with_concurrency(mut self, n: usize) -> Group {
            if n > 0 {
                self.limiter = Some(std::sync::Arc::new(tokio::sync::Semaphore::new(n)));
            }
            self
        }

        /// Wait blocks until all function calls from the method have returned, then returns the
        /// errors collected, one slot per index.
        pub async fn wait(&self) -> Vec<Option<Error>> {
            let handles: Vec<tokio::task::JoinHandle<()>> = std::mem::take(&mut *self.tasks.lock());
            for handle in handles {
                let _ = handle.await;
            }
            let mut guard = self.errs.lock();
            let n = guard.len();
            let mut fresh: Vec<Option<Error>> = Vec::with_capacity(n);
            for _ in 0..n {
                fresh.push(None);
            }
            std::mem::replace(&mut *guard, fresh)
        }

        /// The reference calls the given function in a new tokio task. The error (if any) is stored
        /// at errs[index].
        pub fn spawn<M, T: GroupTask<M>>(&self, f: T, index: usize) {
            let errs = self.errs.clone();
            let limiter = self.limiter.clone();
            let fut = f.run();
            let handle = tokio::spawn(run_group_task(fut, limiter, errs, index));
            self.tasks.lock().push(handle);
        }
    }

    /// Runs one Group task under the concurrency limit; a panic or an error lands in `errs[index]`.
    async fn run_group_task(
        fut: impl std::future::Future<Output = Result<()>>,
        limiter: Option<std::sync::Arc<tokio::sync::Semaphore>>,
        errs: std::sync::Arc<parking_lot::Mutex<Vec<Option<Error>>>>,
        index: usize,
    ) {
        use futures::FutureExt;
        let _permit = match &limiter {
            Some(limiter) => Some(limiter.clone().acquire_owned().await),
            None => None,
        };
        let res = std::panic::AssertUnwindSafe(fut)
            .catch_unwind()
            .await
            .unwrap_or_else(|_| Err(anyhow!("errgroup: task panicked")));
        if let Err(error) = res
            && let Some(slot) = errs.lock().get_mut(index)
        {
            *slot = Some(error);
        }
    }
}
