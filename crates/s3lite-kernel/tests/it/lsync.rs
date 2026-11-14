use s3lite_kernel::domain::kernel::lsync::*;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const SHORT: Duration = Duration::from_millis(120);

#[tokio::test]
async fn write_lock_is_exclusive() {
    let m = NewLRWMutex();
    m.Lock().await;
    assert!(!m.GetLock(CancellationToken::new(), "id", "src", SHORT).await, "second writer times out");
    assert!(!m.GetRLock(CancellationToken::new(), "id", "src", SHORT).await, "reader blocked by writer");
    m.Unlock();
    assert!(m.GetLock(CancellationToken::new(), "id", "src", SHORT).await);
    m.Unlock();
}

#[tokio::test]
async fn read_locks_are_shared_and_block_writers() {
    let m = NewLRWMutex();
    m.RLock().await;
    assert!(m.GetRLock(CancellationToken::new(), "a", "s", SHORT).await);
    assert!(!m.GetLock(CancellationToken::new(), "a", "s", SHORT).await, "writer waits for both readers");
    m.RUnlock();
    assert!(!m.GetLock(CancellationToken::new(), "a", "s", SHORT).await, "one reader left");
    m.RUnlock();
    assert!(m.GetLock(CancellationToken::new(), "a", "s", SHORT).await);
    m.Unlock();
}

#[tokio::test]
async fn a_waiting_writer_gets_the_lock_when_it_is_released() {
    let m = Arc::new(NewLRWMutex());
    m.Lock().await;
    let waiter = {
        let m = m.clone();
        tokio::spawn(async move { m.GetLock(CancellationToken::new(), "w", "s", Duration::from_secs(10)).await })
    };
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!waiter.is_finished());
    m.Unlock();
    assert!(waiter.await.unwrap());
    m.Unlock();
}

#[tokio::test]
async fn cancellation_stops_the_wait() {
    let m = Arc::new(NewLRWMutex());
    m.Lock().await;
    let ctx = CancellationToken::new();
    let waiter = {
        let (m, ctx) = (m.clone(), ctx.clone());
        tokio::spawn(async move { m.GetLock(ctx, "w", "s", Duration::from_secs(30)).await })
    };
    tokio::time::sleep(Duration::from_millis(60)).await;
    ctx.cancel();
    assert!(!waiter.await.unwrap());
    // an already cancelled context never even tries
    let done = CancellationToken::new();
    done.cancel();
    let free = NewLRWMutex();
    assert!(!free.GetLock(done.clone(), "x", "y", Duration::from_secs(1)).await);
    assert!(!free.GetRLock(done, "x", "y", Duration::from_secs(1)).await);
}

#[tokio::test]
async fn zero_timeout_fails_even_when_the_lock_is_free() {
    let m = NewLRWMutex();
    assert!(!m.GetLock(CancellationToken::new(), "x", "y", Duration::ZERO).await);
}

#[tokio::test]
async fn huge_timeouts_do_not_overflow() {
    let m = NewLRWMutex();
    assert!(m.GetLock(CancellationToken::new(), "x", "y", Duration::MAX).await);
    m.Unlock();
}

#[test]
fn unlock_without_lock_panics_with_the_documented_messages() {
    let m = NewLRWMutex();
    assert_eq!(s3lite_testkit::catch_panic(|| m.Unlock()).unwrap_err(), "Trying to Unlock() while no Lock() is active");
    assert_eq!(s3lite_testkit::catch_panic(|| m.RUnlock()).unwrap_err(), "Trying to RUnlock() while no RLock() is active");
}

#[tokio::test]
async fn unlock_kind_must_match_the_lock_kind() {
    let m = NewLRWMutex();
    m.Lock().await;
    assert!(s3lite_testkit::catch_panic(|| m.RUnlock()).is_err(), "a writer cannot be released as a reader");
    m.Unlock();
    m.RLock().await;
    assert!(s3lite_testkit::catch_panic(|| m.Unlock()).is_err(), "a reader cannot be released as a writer");
    m.RUnlock();
}

#[tokio::test]
async fn a_panic_while_unlocking_does_not_poison_the_state() {
    let m = NewLRWMutex();
    assert!(s3lite_testkit::catch_panic(|| m.Unlock()).is_err());
    // parking_lot mutexes do not poison: the lock is still usable
    assert!(m.GetLock(CancellationToken::new(), "x", "y", SHORT).await);
    m.Unlock();
}

#[tokio::test]
async fn force_unlock_clears_any_state() {
    let m = NewLRWMutex();
    m.Lock().await;
    m.ForceUnlock();
    assert!(m.GetLock(CancellationToken::new(), "x", "y", SHORT).await);
    m.ForceUnlock();
    m.RLock().await;
    m.RLock().await;
    m.ForceUnlock();
    assert!(m.GetLock(CancellationToken::new(), "x", "y", SHORT).await);
    m.Unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drlocker_takes_the_read_side() {
    let m = Arc::new(NewLRWMutex());
    let l = m.DRLocker();
    let l2 = m.DRLocker();
    tokio::task::block_in_place(move || {
        l.Lock();
        l2.Lock(); // readers share
        l.Unlock();
        l2.Unlock();
    });
    assert!(m.GetLock(CancellationToken::new(), "x", "y", SHORT).await, "all readers released");
    m.Unlock();
}

/// ten read-modify-write rounds under the write lock (the yield between read and write would lose updates without it)
async fn bump(m: Arc<LRWMutex>, counter: Arc<parking_lot::Mutex<u32>>) {
    for _ in 0..10 {
        m.Lock().await;
        let v = *counter.lock();
        tokio::task::yield_now().await;
        *counter.lock() = v + 1;
        m.Unlock();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_tasks_increment_a_counter_under_the_write_lock() {
    let m = Arc::new(NewLRWMutex());
    let counter = Arc::new(parking_lot::Mutex::new(0u32));
    let mut hs = Vec::new();
    for _ in 0..8 {
        let (m, counter) = (m.clone(), counter.clone());
        hs.push(tokio::spawn(bump(m, counter)));
    }
    for h in hs {
        h.await.unwrap();
    }
    assert_eq!(*counter.lock(), 80, "no lost updates");
}
