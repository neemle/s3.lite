use super::*;
use std::sync::atomic::Ordering;

#[tokio::test(start_paused = true)]
async fn scanner_pacing_accounts_for_yields_and_leaves_canceled_waits_out() {
    let app = Box::leak(Box::new(AppState::new()));
    let service = ScannerService::of(app);
    let yields = &app.scanner.scanner_metrics.operations[ScannerMetricYield as usize];
    let ctx = Ctx::background();

    service.log_metric(ScannerMetricYield, &["records", "archive"])(HashMap::new());
    assert_eq!(yields.load(Ordering::SeqCst), 1);
    service.sleep(&ctx, Duration::from_millis(2)).await;
    assert_eq!(yields.load(Ordering::SeqCst), 2);

    let timer = service.timer(&ctx);
    // The scanner measures work with a standard monotonic clock before sleeping on Tokio time.
    std::thread::sleep(Duration::from_millis(1));
    assert!(timer.await.is_some());
    assert_eq!(yields.load(Ordering::SeqCst), 3);

    let stopping = ctx.child();
    stopping.cancel();
    service.sleep(&stopping, Duration::from_millis(2)).await;
    assert!(service.timer(&stopping).await.is_none());
    assert_eq!(yields.load(Ordering::SeqCst), 3);
}
