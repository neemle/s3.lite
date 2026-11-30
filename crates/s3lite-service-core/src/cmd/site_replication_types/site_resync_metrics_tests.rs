use super::*;

#[tokio::test(start_paused = true)]
async fn shutdown_stops_the_loader_while_it_waits_for_the_object_layer() {
    let app = Box::leak(Box::new(AppState::new()));
    let metrics = SiteResyncMetrics {
        rw_mutex: PLRwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    };
    let ctx = Ctx::background().child();
    let mut loader = std::pin::pin!(metrics.init(&ctx));
    assert!(futures::poll!(&mut loader).is_pending());

    ctx.cancel();

    tokio::time::timeout(Duration::from_millis(10), loader)
        .await
        .expect("shutdown should end the loader before the next retry");
}
