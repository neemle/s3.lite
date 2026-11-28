use super::*;
use crate::bucket_targets::tests::target_registry_without_probes;

#[tokio::test(start_paused = true)]
async fn periodic_reload_replaces_stale_health_entries_and_stops_on_cancellation() {
    let registry = Arc::new(target_registry_without_probes());
    let stale = ::url::Url::parse("http://old.example:9000").unwrap();
    registry.init_hc(&stale);
    let target = admin_types::BucketTarget {
        endpoint: "replacement.example:9000".into(),
        target_bucket: "archive".into(),
        secure: true,
        ..Default::default()
    };
    registry.targets_map.lock().insert("source".into(), vec![target]);
    let ctx = Ctx::background();

    tokio::join!(reload_health_checkers_loop(registry.clone(), ctx.clone()), async {
        tokio::time::sleep(DEFAULT_HEALTH_CHECK_RELOAD_DURATION + Duration::from_millis(1)).await;
        ctx.cancel();
    });

    let updated = registry.health_stats();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated["replacement.example:9000"].scheme, "https");
    assert!(updated["replacement.example:9000"].online);
}
