//! Panic isolation primitives: the one place that turns a panic into a value.
//!
//! Panics are only isolatable with `panic = "unwind"` (the default; never set `panic = "abort"` in a profile
//! that ships). Code that runs user callbacks or spawns tasks goes through these helpers, so a panic in one
//! callback or task is reported as an error and the others keep running:
//!
//! * [`guarded`] runs a closure and returns `Err(TaskPanic)` instead of unwinding into the caller;
//! * [`join_result`] / [`spawn_isolated`] map a tokio `JoinError` to [`TaskError`] and never re-panic;
//! * [`supervise`] restarts a task that keeps panicking, with a back-off, and reports every panic it saw.
use std::any::Any;
use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

#[cfg(test)]
#[path = "panics_regression_tests.rs"]
mod regression_tests;
#[cfg(test)]
#[path = "panics_tests.rs"]
mod tests;

/// A captured panic: the payload text (`&str` and `String` payloads; anything else is named).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPanic {
    pub message: String,
}

/// Why a spawned task did not produce a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskError {
    Panicked(TaskPanic),
    Cancelled,
}

impl std::fmt::Display for TaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskError::Panicked(panic) => write!(f, "task panicked: {}", panic.message),
            TaskError::Cancelled => write!(f, "task cancelled"),
        }
    }
}

impl std::error::Error for TaskError {}

/// The text of a panic payload.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&'static str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

/// Runs `f`, converting a panic into `Err(TaskPanic)`.
pub fn guarded<R>(f: impl FnOnce() -> R) -> Result<R, TaskPanic> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| TaskPanic { message: panic_message(&*payload) })
}

/// Maps the result of awaiting a tokio task handle; a panic inside the task is `Panicked`, an abort `Cancelled`.
pub fn join_result<T>(result: Result<T, tokio::task::JoinError>) -> Result<T, TaskError> {
    result.map_err(|error| {
        if error.is_panic() {
            TaskError::Panicked(TaskPanic { message: panic_message(&*error.into_panic()) })
        } else {
            TaskError::Cancelled
        }
    })
}

/// Spawns `fut` on the current runtime and waits for it; a panic inside is returned, not propagated.
pub async fn spawn_isolated<T: Send + 'static>(fut: impl Future<Output = T> + Send + 'static) -> Result<T, TaskError> {
    join_result(tokio::spawn(fut).await)
}

/// Runs the task made by `make(attempt)` until it finishes without panicking, restarting it after each panic
/// (sleeping `backoff` in between) at most `max_restarts` times. Returns the panics seen, in order.
pub async fn supervise<F, Fut>(mut make: F, max_restarts: u32, backoff: Duration) -> Vec<TaskPanic>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut seen = Vec::new();
    for attempt in 0..=max_restarts {
        match spawn_isolated(make(attempt)).await {
            Ok(()) => break,
            Err(TaskError::Panicked(panic)) => seen.push(panic),
            Err(TaskError::Cancelled) => break,
        }
        if attempt < max_restarts {
            tokio::time::sleep(backoff).await;
        }
    }
    seen
}
