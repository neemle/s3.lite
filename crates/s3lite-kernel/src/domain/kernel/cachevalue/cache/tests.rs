use super::{cache_functions::now_ms, new, new_from_func, Cache, Opts};
use anyhow::anyhow;
use std::sync::{mpsc, Arc};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

const TTL: Duration = Duration::from_secs(60 * 60);

#[test]
fn a_cache_miss_reuses_a_refresh_that_completed_before_it_obtained_the_lock() {
    let refreshes = Arc::new(AtomicUsize::new(0));
    let observed = refreshes.clone();
    let cache = new_from_func(TTL, Opts::default(), Arc::new(move || {
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(8192_u64)
    }));

    assert_eq!(cache.get_value().unwrap(), 8192);
    // A caller that recorded its miss before that refresh still rechecks
    // the value after taking the update lock.
    assert_eq!(cache.get_after_miss(TTL.as_millis() as i64).unwrap(), 8192);
    assert_eq!(refreshes.load(Ordering::SeqCst), 1);
}

fn simulate_elapsed<T>(cache: &Cache<T>, age: Duration) {
    cache.last_update_ms.store(now_ms() - age.as_millis() as i64, Ordering::SeqCst);
}

#[test]
fn synchronous_metrics_keep_the_last_value_only_after_a_successful_refresh() {
    let refreshes = Arc::new(AtomicUsize::new(0));
    let recorded = refreshes.clone();
    let cache = new::<u64>();
    cache.init_once(
        TTL,
        Opts { return_last_good: true, ..Default::default() },
        Arc::new(move || match recorded.fetch_add(1, Ordering::SeqCst) {
            1 => Ok(8192),
            _ => Err(anyhow!("disk usage probe unavailable")),
        }),
    );
    cache.init_once(TTL, Opts::default(), Arc::new(|| Ok(512)));

    assert_eq!(cache.get_value().unwrap_err().to_string(), "disk usage probe unavailable");
    assert_eq!(cache.get_value().unwrap(), 8192);
    assert_eq!(cache.get_value().unwrap(), 8192);
    assert_eq!(refreshes.load(Ordering::SeqCst), 2);

    simulate_elapsed(&cache, 3 * TTL);
    assert_eq!(cache.get_value().unwrap(), 8192);
    assert_eq!(refreshes.load(Ordering::SeqCst), 3);
}

#[test]
fn a_synchronous_caller_can_read_an_async_cache_and_sees_an_expired_refresh_failure() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let cache = new::<u64>();
    cache.init_once_async(TTL, Opts::default(), Arc::new(move || {
        let attempt = observed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match attempt {
                0 => Ok(16384),
                _ => Err(anyhow!("storage statistics unavailable")),
            }
        })
    }));
    assert_eq!(cache.get_value().unwrap(), 16384);
    assert_eq!(cache.get_value().unwrap(), 16384);
    simulate_elapsed(&cache, TTL + TTL / 2);
    assert_eq!(cache.get_value().unwrap_err().to_string(), "storage statistics unavailable");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_cache_reads_only_after_an_update_function_is_registered() {
    let uninitialized = new::<u64>();
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| uninitialized.get_value())).unwrap_err();
    assert_eq!(crate::panics::panic_message(&*error), "cachevalue: updateFn not set");
}

#[tokio::test]
async fn asynchronous_refresh_errors_do_not_silently_use_expired_usage_by_default() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = new::<i32>();
    cache.init_once_async(TTL, Opts::default(), Arc::new(move || {
        let attempt = calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match attempt {
                0 => Ok(8192),
                _ => Err(anyhow!("quota refresh unavailable")),
            }
        })
    }));
    assert_eq!(cache.get_async().await.unwrap(), 8192);
    simulate_elapsed(&cache, 3 * TTL);
    assert_eq!(cache.get_async().await.unwrap_err().to_string(), "quota refresh unavailable");
}

#[test]
fn stale_synchronous_usage_requests_share_one_background_refresh() {
    let (entered, started) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = std::sync::Mutex::new(wait);
    let refreshes = Arc::new(AtomicUsize::new(0));
    let recorded = refreshes.clone();
    let cache = new_from_func(TTL, Opts { no_wait: true, ..Default::default() }, Arc::new(move || {
        match recorded.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(8192),
            _ => {
                entered.send(()).unwrap();
                wait.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(16384)
            }
        }
    }));

    assert_eq!(cache.get_value().unwrap(), 8192);
    simulate_elapsed(&cache, TTL + TTL / 2);
    assert_eq!(cache.get_value().unwrap(), 8192);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let while_updating = cache.get_value();
    release.send(()).unwrap();
    drop(cache.updating.lock());

    assert_eq!(while_updating.unwrap(), 8192);
    assert_eq!(cache.get_value().unwrap(), 16384);
    assert_eq!(refreshes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn concurrent_asynchronous_misses_wait_for_one_quota_refresh() {
    let release = Arc::new(Notify::new());
    let refreshes = Arc::new(AtomicUsize::new(0));
    let cache = new();
    cache.init_once_async(TTL, Opts::default(), Arc::new({
        let release = release.clone();
        let refreshes = refreshes.clone();
        move || {
            let release = release.clone();
            let refreshes = refreshes.clone();
            Box::pin(async move {
                let attempt = refreshes.fetch_add(1, Ordering::SeqCst);
                assert_eq!(attempt, 0, "the follower must reuse the updated value");
                release.notified().await;
                Ok(8192)
            })
        }
    }));

    let leader = cache.get_async();
    let follower = cache.get_async();
    tokio::pin!(leader, follower);
    assert!(futures::poll!(&mut leader).is_pending());
    assert!(futures::poll!(&mut follower).is_pending());
    release.notify_one();
    assert_eq!(leader.await.unwrap(), 8192);
    assert_eq!(follower.await.unwrap(), 8192);
    assert_eq!(cache.get_async().await.unwrap(), 8192);
    assert_eq!(refreshes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn asynchronous_quota_lookup_serves_stale_usage_and_retries_after_a_refresh_error() {
    let release = Arc::new(Notify::new());
    let entered = Arc::new(Notify::new());
    let recorded = Arc::new(AtomicUsize::new(0));
    let cache = new();
    cache.init_once_async(
        TTL,
        Opts { return_last_good: true, no_wait: true },
        Arc::new({
            let (release, entered, recorded) = (release.clone(), entered.clone(), recorded.clone());
            move || {
                let (release, entered, recorded) = (release.clone(), entered.clone(), recorded.clone());
                Box::pin(async move {
                    match recorded.fetch_add(1, Ordering::SeqCst) {
                        0 => Err(anyhow!("quota backend unavailable")),
                        1 => Ok(8192),
                        2 => {
                            entered.notify_one();
                            release.notified().await;
                            Err(anyhow!("quota backend unavailable"))
                        }
                        _ => Ok(16384),
                    }
                })
            }
        }),
    );

    assert_eq!(cache.get_async().await.unwrap_err().to_string(), "quota backend unavailable");
    assert_eq!(cache.get_async().await.unwrap(), 8192);
    simulate_elapsed(&cache, TTL + TTL / 2);
    assert_eq!(cache.get_async().await.unwrap(), 8192);
    tokio::time::timeout(Duration::from_secs(5), entered.notified()).await.unwrap();
    assert_eq!(cache.get_async().await.unwrap(), 8192);
    release.notify_one();
    drop(cache.updating_async.lock().await);
    assert_eq!(recorded.load(Ordering::SeqCst), 3);

    simulate_elapsed(&cache, 3 * TTL);
    assert_eq!(cache.get_async().await.unwrap(), 16384);
    assert_eq!(recorded.load(Ordering::SeqCst), 4);
}
