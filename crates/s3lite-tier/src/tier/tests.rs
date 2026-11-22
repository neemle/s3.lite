//! The counters of the downloads from a warm tier and the schedule of the configuration refresh.
use std::time::Duration;
use std::collections::HashMap;
use s3lite_service_core::cmd::RefreshSchedule;
use s3lite_service_core::cmd::TIER_REQUESTS_FAILURE_MD;
use s3lite_service_core::cmd::TIER_REQUESTS_SUCCESS_MD;
use s3lite_service_core::cmd::TIER_TTLBMD;
use s3lite_service_core::cmd::TierMetrics;
use s3lite_service_core::cmd::{AppState, MetricDescription, MetricV2};
use parking_lot::RwLock as PLRwLock;

fn metrics() -> TierMetrics {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let state = &app.tiers;
    TierMetrics {
        rw_mutex: PLRwLock::new(()),
        requests_count: PLRwLock::new(HashMap::new()),
        histogram: state.tier_metrics.histogram.clone(),
    }
}

fn value_of(report: &[MetricV2], description: &MetricDescription, tier: &str) -> Option<f64> {
    report.iter().find(|metric| metric.description.name == description.name && metric.variable_labels.get("tier").is_some_and(|label| label == tier)).map(|metric| metric.value)
}

#[tokio::test]
async fn successes_and_failures_are_counted_per_tier() {
    let metrics = metrics();
    metrics.log_success("COLD");
    metrics.log_success("COLD");
    metrics.log_failure("COLD");
    metrics.log_failure("WARM");
    let report = metrics.report().await;
    assert_eq!(value_of(&report, &TIER_REQUESTS_SUCCESS_MD, "COLD"), Some(2.0));
    assert_eq!(value_of(&report, &TIER_REQUESTS_FAILURE_MD, "COLD"), Some(1.0));
    assert_eq!(value_of(&report, &TIER_REQUESTS_SUCCESS_MD, "WARM"), Some(0.0));
    assert_eq!(value_of(&report, &TIER_REQUESTS_FAILURE_MD, "WARM"), Some(1.0));
}

#[tokio::test]
async fn the_time_to_last_byte_shows_up_in_the_distribution() {
    let metrics = metrics();
    metrics.observe("COLD", Duration::from_millis(250));
    let report = metrics.report().await;
    assert!(report.iter().any(|metric| metric.description.name == TIER_TTLBMD.name), "no distribution in {} metrics", report.len());
}

#[test]
fn the_refresh_waits_its_period_plus_a_part_of_the_jitter() {
    let schedule = RefreshSchedule { period: Duration::from_secs(60), jitter: Duration::from_secs(5) };
    for _ in 0..50 {
        let wait = schedule.next_wait();
        assert!(wait >= schedule.period && wait < schedule.period + schedule.jitter, "{wait:?}");
    }
    assert_eq!(RefreshSchedule::PRODUCTION.period, Duration::from_secs(900));
    let without_jitter = RefreshSchedule { period: Duration::from_secs(3), jitter: Duration::ZERO };
    assert_eq!(without_jitter.next_wait(), Duration::from_secs(3));
}
