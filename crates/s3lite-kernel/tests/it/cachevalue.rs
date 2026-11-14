use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{New, NewFromFunc, AsyncUpdateFn, Opts, UpdateFn};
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
    let c = NewFromFunc(Duration::from_secs(60), Opts::default(), counting(&calls));
    assert_eq!(c.Get().unwrap(), 1);
    assert_eq!(c.Get().unwrap(), 1);
    assert_eq!(c.GetWithCtx().unwrap(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn get_refreshes_after_the_ttl() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = NewFromFunc(Duration::from_millis(30), Opts::default(), counting(&calls));
    assert_eq!(c.Get().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(c.Get().unwrap(), 2);
}

#[test]
fn errors_are_returned_and_not_cached() {
    let fail = Arc::new(AtomicBool::new(true));
    let f = fail.clone();
    let c = NewFromFunc(
        Duration::from_secs(60),
        Opts::default(),
        Arc::new(move || if f.load(Ordering::SeqCst) { Err(anyhow!("backend down")) } else { Ok(7u32) }),
    );
    assert_eq!(c.Get().unwrap_err().to_string(), "backend down");
    fail.store(false, Ordering::SeqCst);
    assert_eq!(c.Get().unwrap(), 7);
}

#[test]
fn return_last_good_hides_a_later_failure() {
    let fail = Arc::new(AtomicBool::new(false));
    let f = fail.clone();
    let c = NewFromFunc(
        Duration::from_millis(20),
        Opts { ReturnLastGood: true, NoWait: false },
        Arc::new(move || if f.load(Ordering::SeqCst) { Err(anyhow!("down")) } else { Ok("fresh".to_string()) }),
    );
    assert_eq!(c.Get().unwrap(), "fresh");
    fail.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(c.Get().unwrap(), "fresh", "the last good value is served while the source fails");
}

#[test]
fn return_last_good_does_not_help_before_the_first_success() {
    let c = NewFromFunc(Duration::from_secs(1), Opts { ReturnLastGood: true, NoWait: false }, Arc::new(|| Err::<u8, _>(anyhow!("never worked"))));
    assert_eq!(c.Get().unwrap_err().to_string(), "never worked");
}

#[test]
fn no_wait_serves_the_stale_value_and_refreshes_in_the_background() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = NewFromFunc(Duration::from_millis(100), Opts { ReturnLastGood: false, NoWait: true }, counting(&calls));
    assert_eq!(c.Get().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(130)); // older than ttl, younger than 2 * ttl
    assert_eq!(c.Get().unwrap(), 1, "stale value returned immediately");
    // the background refresh lands shortly after
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < 2 {
        assert!(std::time::Instant::now() < deadline, "background refresh did not run");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(c.Get().unwrap(), 2);
}

#[test]
fn init_once_sets_the_function_a_single_time() {
    let c = New::<u32>();
    c.InitOnce(Duration::from_secs(60), Opts::default(), Arc::new(|| Ok(1)));
    c.InitOnce(Duration::from_secs(60), Opts::default(), Arc::new(|| Ok(2)));
    assert_eq!(c.Get().unwrap(), 1);
}

#[test]
fn get_without_a_function_panics() {
    let c = New::<u32>();
    let msg = s3lite_testkit::catch_panic(|| c.Get()).unwrap_err();
    assert_eq!(msg, "cachevalue: updateFn not set");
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
    let c = New::<usize>();
    c.InitOnceAsync(Duration::from_millis(40), Opts::default(), async_counting(&calls));
    assert_eq!(c.GetAsync().await.unwrap(), 1);
    assert_eq!(c.GetAsync().await.unwrap(), 1);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(c.GetAsync().await.unwrap(), 2);
}

#[tokio::test]
async fn get_async_errors_and_last_good() {
    let fail = Arc::new(AtomicBool::new(true));
    let f = fail.clone();
    let c = New::<u8>();
    c.InitOnceAsync(
        Duration::from_millis(20),
        Opts { ReturnLastGood: true, NoWait: false },
        Arc::new(move || {
            let f = f.clone();
            Box::pin(async move { if f.load(Ordering::SeqCst) { Err(anyhow!("async down")) } else { Ok(5) } })
        }),
    );
    assert_eq!(c.GetAsync().await.unwrap_err().to_string(), "async down");
    fail.store(false, Ordering::SeqCst);
    assert_eq!(c.GetAsync().await.unwrap(), 5);
    fail.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(c.GetAsync().await.unwrap(), 5);
}

#[tokio::test]
async fn get_async_no_wait_returns_stale_and_refreshes_in_a_task() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = New::<usize>();
    c.InitOnceAsync(Duration::from_millis(100), Opts { ReturnLastGood: false, NoWait: true }, async_counting(&calls));
    assert_eq!(c.GetAsync().await.unwrap(), 1);
    tokio::time::sleep(Duration::from_millis(130)).await;
    assert_eq!(c.GetAsync().await.unwrap(), 1);
    // a second stale read while the refresh is still pending does not start another one
    assert_eq!(c.GetAsync().await.unwrap(), 1);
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
    let c = New::<usize>();
    c.InitOnceAsync(Duration::from_secs(60), Opts::default(), async_counting(&calls));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let got = rt.block_on(async { tokio::task::spawn_blocking({ let c = c.clone(); move || c.Get().unwrap() }).await.unwrap() });
    assert_eq!(got, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn async_update_function_without_setup_panics_in_the_sync_path() {
    // InitOnce was never called: neither function is set
    let c = New::<u8>();
    assert!(s3lite_testkit::catch_panic(|| c.update()).is_err());
}
