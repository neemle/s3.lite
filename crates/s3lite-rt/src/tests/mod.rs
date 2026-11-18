//! Unit tests of the crate root: the sync-to-async bridge. All tests of the crate live in `src/` so that one test
//! binary counts every path of every generic function through a single instantiation.
mod bounded;
mod io;
mod pipe;
mod singleflight;
pub(crate) mod support;

use crate::{block_on, block_on_with, blocking, close_and_wait, RuntimeMemory};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::oneshot;
use tokio_util::task::TaskTracker;

/// The one future type every `block_on` test drives: it waits for `input`, and records that it went to sleep.
async fn probe(mut input: oneshot::Receiver<u32>, parked: Arc<AtomicBool>) -> u32 {
    std::future::poll_fn(|context| {
        let polled = Pin::new(&mut input).poll(context);
        if polled.is_pending() {
            parked.store(true, Ordering::SeqCst);
        }
        polled
    })
    .await
    .expect("the sender stays alive until it has sent")
}

/// Runs `probe` through `drive`. With `deferred` the value is sent from another thread only once the probe is parked,
/// so the executor has to be woken up; otherwise the value is there before the first poll.
fn run(drive: impl FnOnce(std::pin::Pin<Box<dyn Future<Output = u32> + Send>>) -> u32, deferred: bool) -> u32 {
    let (sender, receiver) = oneshot::channel();
    let parked = Arc::new(AtomicBool::new(false));
    let feeder = if deferred {
        let parked = parked.clone();
        Some(std::thread::spawn(move || {
            while !parked.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            sender.send(41).expect("the probe still waits");
        }))
    } else {
        sender.send(41).expect("the probe still waits");
        None
    };
    let value = drive(Box::pin(probe(receiver, parked)));
    if let Some(feeder) = feeder {
        feeder.join().expect("feeder");
    }
    value
}

fn through(memory: &Arc<RuntimeMemory>) -> impl FnOnce(Pin<Box<dyn Future<Output = u32> + Send>>) -> u32 {
    let memory = memory.clone();
    move |future| block_on_with(&memory, future)
}

fn multi_thread() -> Runtime {
    Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime")
}

fn forty_two() -> u32 {
    42
}

#[test]
fn a_plain_thread_without_a_remembered_runtime_parks_until_woken() {
    let memory = Arc::new(RuntimeMemory::new());
    assert!(memory.recall().is_none());
    assert_eq!(run(through(&memory), false), 41, "a value that is already there");
    assert_eq!(run(through(&memory), true), 41, "a value that arrives later wakes the parked thread");
    assert!(memory.recall().is_none(), "a plain thread remembers nothing");
}

#[test]
fn a_multi_thread_worker_remembers_its_runtime_and_a_newer_runtime_replaces_it() {
    let memory = Arc::new(RuntimeMemory::new());
    let first = multi_thread();
    let on_worker = |memory: Arc<RuntimeMemory>| async move {
        tokio::spawn(async move { run(through(&memory), true) }).await.expect("worker task")
    };
    assert_eq!(first.block_on(on_worker(memory.clone())), 41);
    let remembered = memory.recall().expect("remembered by the worker");
    assert_eq!(remembered.id(), first.handle().id());
    // the same runtime again: nothing to replace
    assert_eq!(first.block_on(on_worker(memory.clone())), 41);
    assert_eq!(memory.recall().expect("still remembered").id(), first.handle().id());

    let second = multi_thread();
    assert_eq!(second.block_on(on_worker(memory.clone())), 41);
    assert_eq!(memory.recall().expect("replaced").id(), second.handle().id());

    // a plain thread now drives its future on the remembered runtime
    let from_plain_thread = {
        let memory = memory.clone();
        std::thread::spawn(move || run(through(&memory), true)).join().expect("plain thread")
    };
    assert_eq!(from_plain_thread, 41);
}

#[test]
fn a_current_thread_runtime_polls_on_the_calling_thread() {
    let memory = Arc::new(RuntimeMemory::new());
    let runtime = Builder::new_current_thread().enable_all().build().expect("runtime");
    let value = runtime.block_on(async { run(through(&memory), false) });
    assert_eq!(value, 41);
    assert!(memory.recall().is_none(), "only multi-thread runtimes are remembered");
}

#[test]
fn the_server_wide_block_on_drives_a_future() {
    assert_eq!(run(block_on, false), 41);
}

#[test]
fn blocking_runs_inline_everywhere_and_hands_the_worker_over_on_a_multi_thread_runtime() {
    assert_eq!(blocking(forty_two), 42, "no runtime");
    let current = Builder::new_current_thread().build().expect("runtime");
    assert_eq!(current.block_on(async { blocking(forty_two) }), 42, "current_thread runtime");
    let runtime = multi_thread();
    let on_worker = runtime.block_on(async { tokio::spawn(async { blocking(forty_two) }).await.expect("worker task") });
    assert_eq!(on_worker, 42, "multi-thread worker");
}

#[test]
fn close_and_wait_returns_once_every_token_is_gone() {
    let tracker = TaskTracker::new();
    let token = tracker.token();
    let waiter = {
        let tracker = tracker.clone();
        std::thread::spawn(move || close_and_wait(&tracker))
    };
    drop(token);
    waiter.join().expect("waiter");
    assert!(tracker.is_empty());
    assert!(tracker.is_closed());
}
