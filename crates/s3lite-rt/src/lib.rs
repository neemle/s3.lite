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

/// Handle of the server runtime, remembered by `block_on` calls made on a multi-thread runtime thread. Sync
/// Go-style helper threads (S3 Select's jstream scanner / PReader splitter, ...) are plain `std::thread`s that
/// carry no tokio context; their blocking reads of async object readers must still run on the server runtime.
/// The latest registration wins so that a handle of a runtime that has since been dropped (tests create one
/// runtime per test) is replaced as soon as any thread of a newer runtime calls `block_on`.
static RT_HANDLE: std::sync::RwLock<Option<tokio::runtime::Handle>> = std::sync::RwLock::new(None);

thread_local! {
    static REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn remember(handle: &tokio::runtime::Handle) {
    if REGISTERED.with(|registered| registered.replace(true)) {
        return;
    }
    if let Ok(mut guard) = RT_HANDLE.write() {
        *guard = Some(handle.clone());
    }
}

fn remembered() -> Option<tokio::runtime::Handle> {
    RT_HANDLE.read().ok().and_then(|guard| guard.clone())
}

struct ThreadWaker(std::thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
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
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                remember(&handle);
                tokio::task::block_in_place(|| handle.block_on(f))
            } else {
                park_block_on(f)
            }
        }
        Err(_) => match remembered() {
            Some(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => handle.block_on(f),
            _ => park_block_on(f),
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
mod tests {
    use super::{block_on, close_and_wait};
    use std::time::Duration;

    // A future that needs the tokio timer driver: proves the work really runs on the runtime.
    async fn slow_value(value: u32) -> u32 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        value
    }

    // The bridge called from a worker, from a nested call, from a spawn_blocking thread and from a plain thread.
    async fn block_on_inside_runtime() {
        let on_worker = tokio::spawn(async { block_on(slow_value(7)) }).await.unwrap();
        assert_eq!(on_worker, 7);
        let nested = tokio::spawn(async { block_on(async { block_on(slow_value(3)) + 1 }) }).await.unwrap();
        assert_eq!(nested, 4);
        let on_blocking = tokio::task::spawn_blocking(|| block_on(slow_value(9))).await.unwrap();
        assert_eq!(on_blocking, 9);
        let on_thread = std::thread::spawn(|| block_on(slow_value(11))).join().unwrap();
        assert_eq!(on_thread, 11);
    }

    #[test]
    fn block_on_bridge_never_panics() {
        // Outside any runtime: ready futures resolve on the park/unpark executor.
        assert_eq!(block_on(async { 1 + 1 }), 2);

        // Inside a multi-thread runtime: from a worker (block_in_place), from a spawn_blocking thread, from a
        // nested call, and from a plain std::thread that remembers the runtime handle.
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(block_on_inside_runtime());

        // a tracker drains once its token is released, from a plain thread as well
        let tracker = tokio_util::task::TaskTracker::new();
        let token = tracker.token();
        let waiter = {
            let tracker = tracker.clone();
            std::thread::spawn(move || close_and_wait(&tracker))
        };
        std::thread::sleep(Duration::from_millis(20));
        assert!(!waiter.is_finished());
        drop(token);
        waiter.join().unwrap();
        assert!(tracker.is_empty());

        // current_thread runtime: must not panic (block_in_place would).
        let ct = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        ct.block_on(async {
            assert_eq!(block_on(async { 5 }), 5);
        });
    }
}
