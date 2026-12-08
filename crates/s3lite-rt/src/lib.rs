//! Runtime helpers shared by the server crates: the sync->async bridge (`block_on`, `blocking`) and the
//! supervised spawner for long-lived background loops (`supervisor`).
//!
//! Synchronous callbacks (std::io adapters, sync callback types, std::thread workers, Drop) must sometimes drive a
//! future; `futures::executor::block_on` panics (EnterError) or deadlocks when called on a tokio worker. This runs the future on the current tokio runtime via
//! `block_in_place` (multi-thread runtime) and never panics when called outside a runtime or on a
//! `current_thread` runtime (see `block_on`).
//!
//! Policy: this bridge is for code that is *forced* to be synchronous (std::io::Read/Write adapters, sync
//! callback types, std::thread workers, Drop). Code that already runs inside an `async fn` must `.await`
//! instead; the classification of the remaining call sites lives in the DOS-79 block_on audit.
#![warn(unused_must_use)]

use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

pub mod bounded;
pub mod io;
pub mod singleflight;
pub mod supervisor;

/// The handle of the server runtime, remembered by `block_on` calls made on a multi-thread runtime thread. Sync
/// reference-style helper threads (S3 Select's jstream scanner / PReader splitter, ...) are plain
/// `std::thread`s that carry no tokio context; their blocking reads of async object readers must still run on
/// the server runtime. The latest registration wins so that a handle of a runtime that has since been dropped
/// (tests create one runtime per test) is replaced as soon as any thread of a newer runtime calls `block_on`.
struct RuntimeMemory {
    handle: std::sync::RwLock<Option<tokio::runtime::Handle>>,
}

impl RuntimeMemory {
    const fn new() -> RuntimeMemory {
        RuntimeMemory { handle: std::sync::RwLock::new(None) }
    }

    fn remember(&self, handle: &tokio::runtime::Handle) {
        let known = self.handle.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if known.as_ref().is_some_and(|remembered| remembered.id() == handle.id()) {
            return;
        }
        drop(known);
        *self.handle.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle.clone());
    }

    fn recall(&self) -> Option<tokio::runtime::Handle> {
        self.handle.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

static SERVER_RUNTIME: RuntimeMemory = RuntimeMemory::new();

struct ThreadWaker(std::thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Minimal park/unpark executor. Unlike `futures::executor::block_on` it has no re-entrancy check, so it does not
/// panic when a future being driven re-enters `block_on`.
fn park_block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Drive `f` to completion from synchronous code.
///
/// * On a multi-thread tokio runtime thread: `block_in_place` + `Handle::block_on`, so the worker's tasks are
///   handed to another worker while this thread blocks.
/// * On a plain thread (no runtime context): runs on the remembered multi-thread server runtime, if one has been
///   seen, otherwise on a park/unpark executor.
/// * On a `current_thread` runtime (e.g. a default `#[tokio::test]`) `block_in_place` would panic, so the future
///   is polled on the calling thread. Futures that need the runtime's timer/IO driver cannot make progress in
///   that case (the only thread that could drive them is the one blocked here); use a multi-thread runtime.
///
/// Never panics because of the runtime flavor or because it is called outside a runtime.
pub fn block_on<F: Future>(f: F) -> F::Output {
    block_on_with(&SERVER_RUNTIME, f)
}

fn block_on_with<F: Future>(memory: &RuntimeMemory, f: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            memory.remember(&handle);
            tokio::task::block_in_place(|| handle.block_on(f))
        }
        Ok(_) => park_block_on(f),
        Err(_) => match memory.recall() {
            Some(handle) => handle.block_on(f),
            None => park_block_on(f),
        },
    }
}

/// Run a blocking *synchronous* call (a condvar wait, a sync reader, ...) from code that may be running on a
/// multi-thread runtime worker: `block_in_place` hands the worker's queue to another thread so the wait cannot
/// starve the task it depends on. On any other thread (plain thread, blocking pool, `current_thread` runtime,
/// no runtime) the call just runs inline and never panics.
pub fn blocking<R>(f: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// Closes `tracker` and blocks the calling thread until every task and token of it is gone (the synchronous twin
/// of `tracker.close(); tracker.wait().await`, for `Drop`/`Close` paths that cannot be async).
pub fn close_and_wait(tracker: &tokio_util::task::TaskTracker) {
    tracker.close();
    block_on(tracker.wait());
}

#[cfg(test)]
mod tests;
