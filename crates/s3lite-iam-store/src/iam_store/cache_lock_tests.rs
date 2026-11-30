use super::*;
use parking_lot::RwLock;
use s3lite_time::Timestamp;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tokio::sync::Notify;

async fn access_held_cache(operation: fn(&RwLock<IamCache>) -> Timestamp) -> Timestamp {
    let cache = Arc::new(RwLock::new(new_iam_cache()));
    let (release, released) = mpsc::channel();
    let acquired = Arc::new(Notify::new());
    let owner_cache = cache.clone();
    let owner_signal = acquired.clone();
    let holder = std::thread::spawn(move || {
        let mut locked = owner_cache.write();
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_001, 0);
        owner_signal.notify_one();
        released.recv_timeout(Duration::from_secs(3)).unwrap();
    });
    acquired.notified().await;

    let started = Arc::new(Notify::new());
    let operation_signal = started.clone();
    let waiting = tokio::spawn(async move {
        operation_signal.notify_one();
        operation(&cache)
    });
    started.notified().await;
    tokio::spawn(async move { release.send(()).unwrap() }).await.unwrap();
    holder.join().unwrap();
    waiting.await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn contended_cache_access_leaves_the_runtime_worker_available_to_release_the_lock() {
    let read = access_held_cache(|cache| read_cache(cache).updated_at).await;
    assert_eq!(read, Timestamp::from_secs_nanos(1_700_000_001, 0));
    let write = access_held_cache(|cache| {
        let mut locked = write_cache(cache);
        assert_eq!(locked.updated_at, Timestamp::from_secs_nanos(1_700_000_001, 0));
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_002, 0);
        locked.updated_at
    }).await;
    assert_eq!(write, Timestamp::from_secs_nanos(1_700_000_002, 0));
}
