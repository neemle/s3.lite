use s3lite_kernel::domain::kernel::lsync::*;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const SHORT: Duration = Duration::from_millis(120);

#[tokio::test]
async fn write_lock_is_exclusive() {
    let lrw_mutex = new_lrw_mutex();
    assert!(lrw_mutex.get_lock(CancellationToken::new(), Duration::MAX).await);
    assert!(!lrw_mutex.get_lock(CancellationToken::new(), SHORT).await, "second writer times out");
    assert!(!lrw_mutex.get_r_lock(CancellationToken::new(), SHORT).await, "reader blocked by writer");
    lrw_mutex.unlock_exclusive();
    assert!(lrw_mutex.get_lock(CancellationToken::new(), SHORT).await);
    lrw_mutex.unlock_exclusive();
}

#[tokio::test]
async fn read_locks_are_shared_and_block_writers() {
    let lrw_mutex = new_lrw_mutex();
    assert!(lrw_mutex.get_r_lock(CancellationToken::new(), Duration::MAX).await);
    assert!(lrw_mutex.get_r_lock(CancellationToken::new(), SHORT).await);
    assert!(!lrw_mutex.get_lock(CancellationToken::new(), SHORT).await, "writer waits for both readers");
    lrw_mutex.r_unlock();
    assert!(!lrw_mutex.get_lock(CancellationToken::new(), SHORT).await, "one reader left");
    lrw_mutex.r_unlock();
    assert!(lrw_mutex.get_lock(CancellationToken::new(), SHORT).await);
    lrw_mutex.unlock_exclusive();
}

#[tokio::test]
async fn a_waiting_writer_gets_the_lock_when_it_is_released() {
    let message = Arc::new(new_lrw_mutex());
    assert!(message.get_lock(CancellationToken::new(), Duration::MAX).await);
    let waiter = {
        let message = message.clone();
        tokio::spawn(async move { message.get_lock(CancellationToken::new(), Duration::from_secs(10)).await })
    };
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!waiter.is_finished());
    message.unlock_exclusive();
    assert!(waiter.await.unwrap());
    message.unlock_exclusive();
}

#[tokio::test]
async fn cancellation_stops_the_wait() {
    let message = Arc::new(new_lrw_mutex());
    assert!(message.get_lock(CancellationToken::new(), Duration::MAX).await);
    let ctx = CancellationToken::new();
    let waiter = {
        let (message, ctx) = (message.clone(), ctx.clone());
        tokio::spawn(async move { message.get_lock(ctx, Duration::from_secs(30)).await })
    };
    tokio::time::sleep(Duration::from_millis(60)).await;
    ctx.cancel();
    assert!(!waiter.await.unwrap());
    // an already cancelled context never even tries
    let done = CancellationToken::new();
    done.cancel();
    let free = new_lrw_mutex();
    assert!(!free.get_lock(done.clone(), Duration::from_secs(1)).await);
    assert!(!free.get_r_lock(done, Duration::from_secs(1)).await);
}

#[tokio::test]
async fn zero_timeout_fails_even_when_the_lock_is_free() {
    let lrw_mutex = new_lrw_mutex();
    assert!(!lrw_mutex.get_lock(CancellationToken::new(), Duration::ZERO).await);
}

#[tokio::test]
async fn huge_timeouts_do_not_overflow() {
    let lrw_mutex = new_lrw_mutex();
    assert!(lrw_mutex.get_lock(CancellationToken::new(), Duration::MAX).await);
    lrw_mutex.unlock_exclusive();
}

#[test]
fn unlock_without_lock_panics_with_the_documented_messages() {
    let lrw_mutex = new_lrw_mutex();
    assert_eq!(s3lite_testkit::catch_panic(|| lrw_mutex.unlock_exclusive()).unwrap_err(), "Trying to Unlock() while no Lock() is active");
    assert_eq!(s3lite_testkit::catch_panic(|| lrw_mutex.r_unlock()).unwrap_err(), "Trying to RUnlock() while no RLock() is active");
}

#[tokio::test]
async fn unlock_kind_must_match_the_lock_kind() {
    let lrw_mutex = new_lrw_mutex();
    assert!(lrw_mutex.get_lock(CancellationToken::new(), Duration::MAX).await);
    assert!(s3lite_testkit::catch_panic(|| lrw_mutex.r_unlock()).is_err(), "a writer cannot be released as a reader");
    lrw_mutex.unlock_exclusive();
    assert!(lrw_mutex.get_r_lock(CancellationToken::new(), Duration::MAX).await);
    assert!(s3lite_testkit::catch_panic(|| lrw_mutex.unlock_exclusive()).is_err(), "a reader cannot be released as a writer");
    lrw_mutex.r_unlock();
}

#[tokio::test]
async fn a_panic_while_unlocking_does_not_poison_the_state() {
    let lrw_mutex = new_lrw_mutex();
    assert!(s3lite_testkit::catch_panic(|| lrw_mutex.unlock_exclusive()).is_err());
    // parking_lot mutexes do not poison: the lock is still usable
    assert!(lrw_mutex.get_lock(CancellationToken::new(), SHORT).await);
    lrw_mutex.unlock_exclusive();
}

/// ten read-modify-write rounds under the write lock (the yield between read and write would lose updates without it)
async fn bump(lrw_mutex: Arc<LRWMutex>, counter: Arc<parking_lot::Mutex<u32>>) {
    for _ in 0..10 {
        assert!(lrw_mutex.get_lock(CancellationToken::new(), Duration::MAX).await);
        let test_counter = *counter.lock();
        tokio::task::yield_now().await;
        *counter.lock() = test_counter + 1;
        lrw_mutex.unlock_exclusive();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_tasks_increment_a_counter_under_the_write_lock() {
    let message = Arc::new(new_lrw_mutex());
    let counter = Arc::new(parking_lot::Mutex::new(0u32));
    let mut hs = Vec::new();
    for _ in 0..8 {
        let (message, counter) = (message.clone(), counter.clone());
        hs.push(tokio::spawn(bump(message, counter)));
    }
    for handle in hs {
        handle.await.unwrap();
    }
    assert_eq!(*counter.lock(), 80, "no lost updates");
}
