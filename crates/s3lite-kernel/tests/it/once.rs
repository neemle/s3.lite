use anyhow::anyhow;
use s3lite_kernel::domain::kernel::once::{Init, NewSingleton};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[test]
fn init_do_runs_until_the_first_success() {
    let init = Init::default();
    let calls = AtomicUsize::new(0);
    // a failing call does not mark it done
    let r = init.Do(|| {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(anyhow!("boom"))
    });
    assert_eq!(r.unwrap_err().to_string(), "boom");
    // the next call runs again and succeeds
    init.Do(|| {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    // once done, f is never called again (even a failing one)
    init.Do(|| {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(anyhow!("never"))
    })
    .unwrap();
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
                init.Do(|| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
                .unwrap();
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
    let ctx = CancellationToken::new();
    let first = init
        .DoWithContext(ctx.clone(), |c| async move {
            assert!(!c.is_cancelled());
            Err(anyhow!("not yet"))
        })
        .await;
    assert_eq!(first.unwrap_err().to_string(), "not yet");
    ctx.cancel();
    // the token handed to f is the caller's one
    init.DoWithContext(ctx.clone(), |c| async move {
        assert!(c.is_cancelled());
        Ok(())
    })
    .await
    .unwrap();
    // done: the closure does not run again
    init.DoWithContext(ctx, |_| async { Err(anyhow!("never")) }).await.unwrap();
}

#[tokio::test]
async fn singleton_blocks_get_until_set() {
    let s = Arc::new(NewSingleton::<String>());
    assert!(!s.IsSet());
    assert!(s.GetNonBlocking().is_none());
    let waiter = {
        let s = s.clone();
        tokio::spawn(async move { s.Get().await })
    };
    tokio::task::yield_now().await;
    assert!(!waiter.is_finished());
    s.Set(Some(Arc::new("v".to_string())));
    assert_eq!(waiter.await.unwrap().as_deref().map(String::as_str), Some("v"));
    assert!(s.IsSet());
    assert_eq!(s.GetNonBlocking().unwrap().as_str(), "v");
    assert_eq!(s.Get().await.unwrap().as_str(), "v");
}

#[tokio::test]
async fn singleton_can_be_set_to_none() {
    let s = NewSingleton::<u8>();
    s.Set(None);
    assert!(s.IsSet());
    assert!(s.Get().await.is_none());
    assert!(s.GetNonBlocking().is_none());
}

#[test]
fn singleton_second_set_panics() {
    let s = NewSingleton::<u8>();
    s.Set(Some(Arc::new(1)));
    let msg = s3lite_testkit::catch_panic(|| s.Set(Some(Arc::new(2)))).unwrap_err();
    assert_eq!(msg, "close of closed channel");
    assert!(s.IsSet());
}
