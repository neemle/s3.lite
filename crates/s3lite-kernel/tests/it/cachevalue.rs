use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{new, new_from_func, AsyncUpdateFn, Opts, UpdateFn};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn counting(calls: &Arc<AtomicUsize>) -> UpdateFn<usize> {
    let calls = calls.clone();
    Arc::new(move || Ok(calls.fetch_add(1, Ordering::SeqCst) + 1))
}

#[test]
fn get_caches_the_value_within_the_ttl() {
    let calls = Arc::new(AtomicUsize::new(0));
    let from_func = new_from_func(Duration::from_secs(60), Opts::default(), counting(&calls));
    assert_eq!(from_func.get_value().unwrap(), 1);
    assert_eq!(from_func.get_value().unwrap(), 1);
    assert_eq!(from_func.get_with_ctx().unwrap(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn get_refreshes_after_the_ttl() {
    let calls = Arc::new(AtomicUsize::new(0));
    let from_func = new_from_func(Duration::from_millis(30), Opts::default(), counting(&calls));
    assert_eq!(from_func.get_value().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(from_func.get_value().unwrap(), 2);
}

#[test]
fn errors_are_returned_and_not_cached() {
    let fail = Arc::new(AtomicBool::new(true));
    let f = fail.clone();
    let from_func = new_from_func(
        Duration::from_secs(60),
        Opts::default(),
        Arc::new(move || if f.load(Ordering::SeqCst) { Err(anyhow!("backend down")) } else { Ok(7usize) }),
    );
    assert_eq!(from_func.get_value().unwrap_err().to_string(), "backend down");
    fail.store(false, Ordering::SeqCst);
    assert_eq!(from_func.get_value().unwrap(), 7);
}

#[test]
fn return_last_good_hides_a_later_failure() {
    let fail = Arc::new(AtomicBool::new(false));
    let f = fail.clone();
    let from_func = new_from_func(
        Duration::from_millis(20),
        Opts { return_last_good: true, no_wait: false },
        Arc::new(move || if f.load(Ordering::SeqCst) { Err(anyhow!("down")) } else { Ok(5usize) }),
    );
    assert_eq!(from_func.get_value().unwrap(), 5);
    fail.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(from_func.get_value().unwrap(), 5, "the last good value is served while the source fails");
}

#[test]
fn return_last_good_does_not_help_before_the_first_success() {
    let from_func = new_from_func(Duration::from_secs(1), Opts { return_last_good: true, no_wait: false }, Arc::new(|| Err::<usize, _>(anyhow!("never worked"))));
    assert_eq!(from_func.get_value().unwrap_err().to_string(), "never worked");
}

#[test]
fn no_wait_serves_the_stale_value_and_refreshes_in_the_background() {
    let calls = Arc::new(AtomicUsize::new(0));
    let from_func = new_from_func(Duration::from_millis(100), Opts { return_last_good: false, no_wait: true }, counting(&calls));
    assert_eq!(from_func.get_value().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(130)); // older than ttl, younger than 2 * ttl
    assert_eq!(from_func.get_value().unwrap(), 1, "stale value returned immediately");
    // the background refresh lands shortly after
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < 2 {
        assert!(std::time::Instant::now() < deadline, "background refresh did not run");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(from_func.get_value().unwrap(), 2);
}

#[test]
fn init_once_sets_the_function_a_single_time() {
    let cache = new::<usize>();
    cache.init_once(Duration::from_secs(60), Opts::default(), Arc::new(|| Ok(1)));
    cache.init_once(Duration::from_secs(60), Opts::default(), Arc::new(|| Ok(2)));
    assert_eq!(cache.get_value().unwrap(), 1);
}

#[test]
fn get_without_a_function_panics() {
    let cache = new::<usize>();
    let message = s3lite_testkit::catch_panic(|| cache.get_value()).unwrap_err();
    assert_eq!(message, "cachevalue: updateFn not set");
}

fn async_counting(calls: &Arc<AtomicUsize>) -> AsyncUpdateFn<usize> {
    let calls = calls.clone();
    Arc::new(move || {
        let calls = calls.clone();
        Box::pin(async move { Ok(calls.fetch_add(1, Ordering::SeqCst) + 1) })
    })
}

#[tokio::test]
async fn get_async_caches_and_refreshes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = new::<usize>();
    cache.init_once_async(Duration::from_millis(40), Opts::default(), async_counting(&calls));
    assert_eq!(cache.get_async().await.unwrap(), 1);
    assert_eq!(cache.get_async().await.unwrap(), 1);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(cache.get_async().await.unwrap(), 2);
}

async fn flaky_async(down: Arc<AtomicBool>) -> anyhow::Result<usize> {
    if down.load(Ordering::SeqCst) {
        return Err(anyhow!("async down"));
    }
    Ok(5)
}

#[tokio::test]
async fn get_async_errors_and_last_good() {
    let fail = Arc::new(AtomicBool::new(true));
    let f = fail.clone();
    let cache = new::<usize>();
    cache.init_once_async(
        Duration::from_millis(20),
        Opts { return_last_good: true, no_wait: false },
        Arc::new(move || {
            let f = f.clone();
            Box::pin(flaky_async(f))
        }),
    );
    assert_eq!(cache.get_async().await.unwrap_err().to_string(), "async down");
    fail.store(false, Ordering::SeqCst);
    assert_eq!(cache.get_async().await.unwrap(), 5);
    fail.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(cache.get_async().await.unwrap(), 5);
}

#[tokio::test]
async fn get_async_no_wait_returns_stale_and_refreshes_in_a_task() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = new::<usize>();
    cache.init_once_async(Duration::from_millis(100), Opts { return_last_good: false, no_wait: true }, async_counting(&calls));
    assert_eq!(cache.get_async().await.unwrap(), 1);
    tokio::time::sleep(Duration::from_millis(130)).await;
    assert_eq!(cache.get_async().await.unwrap(), 1);
    // a second stale read while the refresh is still pending does not start another one
    assert_eq!(cache.get_async().await.unwrap(), 1);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < 2 {
        assert!(std::time::Instant::now() < deadline, "background refresh did not run");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn sync_get_runs_an_async_update_function_via_block_on() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = new::<usize>();
    cache.init_once_async(Duration::from_secs(60), Opts::default(), async_counting(&calls));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let got = rt.block_on(async { tokio::task::spawn_blocking({ let cache = cache.clone(); move || cache.get_value().unwrap() }).await.unwrap() });
    assert_eq!(got, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn async_update_function_without_setup_panics_in_the_sync_path() {
    // InitOnce was never called: neither function is set
    let cache = new::<usize>();
    assert!(s3lite_testkit::catch_panic(|| cache.update()).is_err());
}

#[test]
fn concurrent_gets_share_one_update() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    let cache = new_from_func(
        Duration::from_secs(60),
        Opts::default(),
        Arc::new(move || {
            std::thread::sleep(Duration::from_millis(80));
            Ok(c2.fetch_add(1, Ordering::SeqCst) + 1)
        }),
    );

    let got: Vec<usize> = (0..4)
        .map(|_| {
            let cache = cache.clone();
            std::thread::spawn(move || cache.get_value().unwrap())
        })
        .map(|join_handle| join_handle.join().unwrap())
        .collect();
    assert_eq!(got, vec![1, 1, 1, 1], "everyone sees the value of the single update");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn only_one_background_refresh_runs_at_a_time() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    let from_func = new_from_func(
        Duration::from_millis(100),
        Opts { return_last_good: false, no_wait: true },
        Arc::new(move || {
            let n = c2.fetch_add(1, Ordering::SeqCst) + 1;
            if n > 1 {
                std::thread::sleep(Duration::from_millis(200)); // the refresh is slow
            }
            Ok(n)
        }),
    );
    assert_eq!(from_func.get_value().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(130));
    // two stale reads while the (slow) refresh runs: the second does not start another one
    assert_eq!(from_func.get_value().unwrap(), 1);
    assert_eq!(from_func.get_value().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(from_func.get_value().unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_async_gets_share_one_update() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = new::<usize>();
    let c2 = calls.clone();
    cache.init_once_async(
        Duration::from_secs(60),
        Opts::default(),
        Arc::new(move || {
            let c2 = c2.clone();
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                Ok(c2.fetch_add(1, Ordering::SeqCst) + 1)
            })
        }),
    );
    let hs: Vec<_> = (0..4)
        .map(|_| {
            let cache = cache.clone();
            tokio::spawn(async move { cache.get_async().await.unwrap() })
        })
        .collect();
    for join_handle in hs {
        assert_eq!(join_handle.await.unwrap(), 1);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
