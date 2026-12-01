use super::*;

#[tokio::test]
async fn warm_tier_download_metrics_are_recorded_under_the_tier_name_on_one_node() {
    let node = TiersState::new();
    let other = TiersState::new();
    let tier = "ARCHIVE";
    node.tier_metrics.observe(tier, Duration::from_millis(50));
    node.tier_metrics.log_success(tier);
    node.tier_metrics.log_failure(tier);

    let metrics = node.tier_metrics.report().await;
    for description in [&*TIER_REQUESTS_SUCCESS_MD, &*TIER_REQUESTS_FAILURE_MD] {
        let counter = metrics
            .iter()
            .find(|metric| metric.description.name == description.name)
            .unwrap();
        assert_eq!(counter.variable_labels["tier"], tier);
        assert_eq!(counter.value, 1.0);
    }
    assert!(other.tier_metrics.report().await.is_empty());
}
