use anyhow::anyhow;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::once::{Init, new_singleton};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// The tests pass one closure type to `Do` / `DoWithContext` on purpose: every branch of the generic method is then
// exercised by the same instantiation.
type DoFn = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;
type CtxFn = Box<dyn FnOnce(CancellationToken) -> BoxFuture<'static, anyhow::Result<()>> + Send>;

fn counted(calls: &Arc<AtomicUsize>, result: Option<&'static str>) -> DoFn {
    let calls = calls.clone();
    Box::new(move || {
        calls.fetch_add(1, Ordering::SeqCst);
        match result {
            Some(message) => Err(anyhow!(message)),
            None => Ok(()),
        }
    })
}

fn counted_ctx(calls: &Arc<AtomicUsize>, result: Option<&'static str>, expect_cancelled: bool) -> CtxFn {
    let calls = calls.clone();
    Box::new(move |c: CancellationToken| {
        Box::pin(async move {
            assert_eq!(c.is_cancelled(), expect_cancelled);
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            calls.fetch_add(1, Ordering::SeqCst);
            match result {
                Some(message) => Err(anyhow!(message)),
                None => Ok(()),
            }
        })
    })
}

#[test]
fn init_do_runs_until_the_first_success() {
    let init = Init::default();
    let calls = Arc::new(AtomicUsize::new(0));
    // a failing call does not mark it done
    assert_eq!(init.execute(counted(&calls, Some("boom"))).unwrap_err().to_string(), "boom");
    // the next call runs again and succeeds
    init.execute(counted(&calls, None)).unwrap();
    // once done, f is never called again (even a failing one)
    init.execute(counted(&calls, Some("never"))).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn init_do_is_single_flight_across_threads() {
    let init = Arc::new(Init::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (init, calls) = (init.clone(), calls.clone());
            std::thread::spawn(move || {
                let c = calls.clone();
                let slow: DoFn = Box::new(move || {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    c.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                });
                init.execute(slow).unwrap();
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn init_do_with_context_passes_the_token_and_retries_after_failure() {
    let init = Init::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let ctx = CancellationToken::new();
    let first = init.do_with_context(ctx.clone(), counted_ctx(&calls, Some("not yet"), false)).await;
    assert_eq!(first.unwrap_err().to_string(), "not yet");
    ctx.cancel();
    // the token handed to f is the caller's one
    init.do_with_context(ctx.clone(), counted_ctx(&calls, None, true)).await.unwrap();
    // done: the closure does not run again
    init.do_with_context(ctx, counted_ctx(&calls, Some("never"), true)).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn concurrent_do_with_context_runs_the_function_once() {
    let init = Arc::new(Init::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let hs: Vec<_> = (0..6)
        .map(|_| {
            let (init, calls) = (init.clone(), calls.clone());
            tokio::spawn(async move { init.do_with_context(CancellationToken::new(), counted_ctx(&calls, None, false)).await })
        })
        .collect();
    for h in hs {
        h.await.unwrap().unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the callers that waited on the lock saw it done");
}

#[tokio::test]
async fn singleton_blocks_get_until_set() {
    let s = Arc::new(new_singleton::<String>());
    assert!(!s.is_set());
    assert!(s.get_non_blocking().is_none());
    let waiter = {
        let s = s.clone();
        tokio::spawn(async move { s.get_value().await })
    };
    tokio::task::yield_now().await;
    assert!(!waiter.is_finished());
    s.set(Some(Arc::new("v".to_string())));
    assert_eq!(waiter.await.unwrap().as_deref().map(String::as_str), Some("v"));
    assert!(s.is_set());
    assert_eq!(s.get_non_blocking().unwrap().as_str(), "v");
    assert_eq!(s.get_value().await.unwrap().as_str(), "v");
}

#[tokio::test]
async fn singleton_can_be_set_to_none() {
    let s = new_singleton::<String>();
    s.set(None);
    assert!(s.is_set());
    assert!(s.get_value().await.is_none());
    assert!(s.get_non_blocking().is_none());
}

#[test]
fn singleton_second_set_panics() {
    let s = new_singleton::<String>();
    s.set(Some(Arc::new("one".to_string())));
    let message = s3lite_testkit::catch_panic(|| s.set(Some(Arc::new("two".to_string())))).unwrap_err();
    assert_eq!(message, "close of closed channel");
    assert!(s.is_set());
}
