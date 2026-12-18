//! The bridge from synchronous code to futures, from each place it is called from. One test: what one call learns
//! of the runtime of the process, the later ones use.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use s3lite_rt::{block_on, blocking, close_and_wait};
use tokio::sync::oneshot;
use tokio_util::task::TaskTracker;

/// A value that another thread hands over a little later: the future is pending first.
fn later(value: u8) -> oneshot::Receiver<u8> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        sender.send(value)
    });
    receiver
}

async fn timed(value: u8) -> u8 {
    tokio::time::sleep(Duration::from_millis(1)).await;
    value
}

#[test]
fn a_future_is_run_from_wherever_the_caller_is() {
    // no runtime yet: the thread itself waits
    assert_eq!(block_on(later(1)).expect("a value"), 1);
    assert_eq!(blocking(|| 2), 2);
    within_a_single_threaded_runtime();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async { within_a_multi_threaded_runtime() });
    // a plain thread afterwards is served by that runtime: its timers work
    assert_eq!(block_on(timed(5)), 5);
}

fn within_a_single_threaded_runtime() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        assert_eq!(block_on(later(3)).expect("a value"), 3);
        assert_eq!(blocking(|| 4), 4);
    });
}

fn within_a_multi_threaded_runtime() {
    assert_eq!(block_on(timed(6)), 6);
    // the second call finds the runtime already remembered
    assert_eq!(block_on(timed(7)), 7);
    assert_eq!(blocking(|| block_on(timed(8))), 8);
    let tracker = TaskTracker::new();
    let ran = Arc::new(AtomicBool::new(false));
    let done = ran.clone();
    tracker.spawn(async move {
        timed(9).await;
        done.store(true, Ordering::SeqCst);
    });
    close_and_wait(&tracker);
    assert!(tracker.is_closed() && ran.load(Ordering::SeqCst));
}
