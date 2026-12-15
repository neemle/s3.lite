use s3lite_kernel::domain::kernel::{lsync::new_lrw_mutex, once::Init, workers};
use anyhow::anyhow;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn a_zero_timeout_cannot_acquire_an_unheld_lock() {
    let lock = new_lrw_mutex();
    let ctx = CancellationToken::new();
    assert!(!lock.get_lock(ctx.clone(), Duration::ZERO).await);
    assert!(!lock.get_r_lock(ctx.clone(), Duration::ZERO).await);
    assert!(lock.get_lock(ctx, Duration::from_secs(1)).await);
    lock.unlock_exclusive();
}

#[test]
fn a_disabled_batch_worker_count_has_a_configuration_error() {
    assert_eq!(workers::new(0_usize).unwrap_err().to_string(), "n must be > 0");
}

/// One attempt at an initialization: counted, held until released when `wait`, failed when `fail`.
async fn counted_attempt(release: &tokio::sync::Notify, attempts: &std::cell::Cell<usize>, fail: bool, wait: bool) -> anyhow::Result<()> {
    attempts.set(attempts.get() + 1);
    if wait {
        release.notified().await;
    }
    if fail {
        return Err(anyhow!("configuration reply incomplete"));
    }
    Ok(())
}

#[tokio::test]
async fn queued_initializers_retry_a_failed_attempt_and_share_the_first_success() {
    let init = Init::default();
    let request = CancellationToken::new();
    let release = tokio::sync::Notify::new();
    let attempts = std::cell::Cell::new(0);
    let initialize = |fail, wait| {
        let (release, attempts) = (&release, &attempts);
        move |_| counted_attempt(release, attempts, fail, wait)
    };

    let interrupted = init.do_with_context(request.clone(), initialize(true, true));
    let retry = init.do_with_context(request.clone(), initialize(false, false));
    let peer = init.do_with_context(request.clone(), initialize(true, false));
    tokio::pin!(interrupted, retry, peer);
    assert!(futures::poll!(&mut interrupted).is_pending());
    assert!(futures::poll!(&mut retry).is_pending());
    assert!(futures::poll!(&mut peer).is_pending());
    assert_eq!(attempts.get(), 1);

    release.notify_one();
    assert_eq!(interrupted.await.unwrap_err().to_string(), "configuration reply incomplete");
    retry.await.unwrap();
    peer.await.unwrap();
    init.do_with_context(request, initialize(true, false)).await.unwrap();
    assert_eq!(attempts.get(), 2);
}

#[tokio::test(start_paused = true)]
async fn two_readers_can_share_a_lock_and_each_must_leave_before_a_writer_enters() {
    let lock = new_lrw_mutex();
    let ctx = CancellationToken::new();
    let timeout = Duration::from_secs(1);
    assert!(lock.get_r_lock(ctx.clone(), timeout).await);
    assert!(lock.get_r_lock(ctx.clone(), timeout).await);
    assert!(!lock.get_lock(ctx.clone(), timeout).await);
    lock.r_unlock();
    assert!(!lock.get_lock(ctx.clone(), timeout).await);
    lock.r_unlock();
    assert!(lock.get_lock(ctx.clone(), timeout).await);

    let waiting_reader = lock.get_r_lock(ctx.clone(), timeout);
    tokio::pin!(waiting_reader);
    assert!(futures::poll!(&mut waiting_reader).is_pending());
    ctx.cancel();
    assert!(!waiting_reader.await);
    lock.unlock_exclusive();

    assert!(!lock.get_lock(ctx, timeout).await);
    assert!(lock.get_r_lock(CancellationToken::new(), timeout).await);
    lock.r_unlock();
}

#[tokio::test]
async fn lock_release_rejects_the_wrong_mode_without_releasing_the_holder() {
    let lock = new_lrw_mutex();
    assert!(lock.get_r_lock(CancellationToken::new(), Duration::MAX).await);
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lock.unlock_exclusive())).unwrap_err();
    assert_eq!(s3lite_kernel::panics::panic_message(&*error), "Trying to Unlock() while no Lock() is active");
    lock.r_unlock();
    assert!(lock.get_lock(CancellationToken::new(), Duration::from_secs(1)).await);
    lock.unlock_exclusive();
}

#[tokio::test(start_paused = true)]
async fn a_worker_waiter_leaves_tickets_available_to_the_job_it_is_waiting_for() {
    assert_eq!(workers::new(0).unwrap_err().to_string(), "n must be > 0");
    assert_eq!(workers::sized(0).size(), 1);
    let slots = workers::new(2).unwrap();
    assert_eq!(slots.size(), 2);
    slots.take().await;
    assert!(slots.try_take());
    assert!(!slots.try_take());

    let pending_job = slots.take();
    let finished = slots.wait();
    tokio::pin!(pending_job, finished);
    assert!(futures::poll!(&mut finished).is_pending());
    assert!(futures::poll!(&mut pending_job).is_pending());
    slots.give();
    pending_job.await;
    assert!(!slots.try_take());
    assert!(futures::poll!(&mut finished).is_pending());
    slots.give();
    slots.give();
    finished.await;
}

#[test]
fn worker_counts_and_returns_reject_values_that_cannot_represent_tickets() {
    assert_eq!(workers::new(u64::MAX).unwrap_err().to_string(), "n must be > 0");
    let slots = workers::sized(1);
    assert_eq!(format!("{slots:?}"), "Workers{size: 1}");
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| slots.give())).unwrap_err();
    assert_eq!(s3lite_kernel::panics::panic_message(&*panic), "Wait and Give mismatch");
    assert!(slots.try_take());
    assert!(!slots.try_take());
}

#[tokio::test]
async fn process_shutdown_signals_existing_child_contexts() {
    use s3lite_kernel::domain::kernel::global_context::{GLOBAL_CONTEXT, cancel_global_context};

    let worker = GLOBAL_CONTEXT.child();
    assert!(!worker.is_cancelled());
    cancel_global_context();
    worker.cancelled().await;
    assert!(GLOBAL_CONTEXT.is_cancelled());
}

#[test]
fn failed_synchronous_initialization_can_retry_and_success_is_remembered() {
    let init = Init::default();
    let error = init.execute(|| Err(anyhow!("deployment metadata unavailable"))).unwrap_err();
    assert_eq!(error.to_string(), "deployment metadata unavailable");
    let mut attempts = 0;
    for _ in 0..2 {
        init.execute(|| {
            attempts += 1;
            Ok(())
        }).unwrap();
    }
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn asynchronous_initialization_retries_errors_then_shares_the_success() {
    let init = Init::default();
    let request = CancellationToken::new();
    let error = init.do_with_context(request.clone(), |_| async { Err(anyhow!("configuration reload failed")) }).await.unwrap_err();
    assert_eq!(error.to_string(), "configuration reload failed");
    let allow_success = tokio::sync::Notify::new();
    let first = init.do_with_context(request.clone(), |_| async {
        allow_success.notified().await;
        Ok(())
    });
    let second = init.do_with_context(request.clone(), |_| async {
        panic!("a pending caller should reuse the initialization")
    });
    tokio::pin!(first, second);
    assert!(futures::poll!(&mut first).is_pending());
    assert!(futures::poll!(&mut second).is_pending());
    allow_success.notify_one();
    first.await.unwrap();
    second.await.unwrap();
    init.do_with_context(request, |_| async { panic!("already initialized") }).await.unwrap();
}
