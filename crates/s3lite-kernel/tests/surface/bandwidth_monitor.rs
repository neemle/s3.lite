use s3lite_kernel::internal::bucket::bandwidth::rate::new_limiter;
use s3lite_kernel::internal::bucket::bandwidth::{new_monitor, select_buckets, BucketOptions, Monitor};
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn a_restarted_bandwidth_tracker_takes_a_sample_and_stops_on_shutdown() {
    use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let bucket = photos();
    let ctx = CancellationToken::new();
    let measurement = Arc::new(new_bucket_measurement(Instant::now() - Duration::from_secs(2)));
    measurement.increment_bytes(4096);
    let monitor = Monitor {
        buckets_throttle: Default::default(),
        buckets_measurement: parking_lot::RwLock::new([(bucket, measurement.clone())].into()),
        bucket_moving_avg_ticker: parking_lot::Mutex::new(None),
        ctx: ctx.clone(),
        node_count: 1,
    };
    let tracker = tokio::spawn(async move { monitor.track_ewma().await });
    tokio::time::timeout(Duration::from_secs(1), async {
        while measurement.get_exp_moving_avg_bytes_per_second() == 0.0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    let rate = measurement.get_exp_moving_avg_bytes_per_second();
    assert!(rate.is_finite() && rate > 0.0);

    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(1), tracker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn shutdown_releases_the_monitor_owned_by_the_bandwidth_tracker() {
    use std::{sync::Arc, time::Duration};

    let ctx = CancellationToken::new();
    let monitor = new_monitor(ctx.clone(), 1);
    assert!(Arc::strong_count(&monitor) > 1);

    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(1), async {
        while Arc::strong_count(&monitor) > 1 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(Arc::strong_count(&monitor), 1);
}

#[tokio::test]
async fn a_request_above_the_burst_is_refused() {
    let limiter = new_limiter(100.0, 10);
    let error = limiter.wait_n(&CancellationToken::new(), 11).await.unwrap_err();
    assert_eq!(error.to_string(), "rate: Wait(n=11) exceeds limiter's burst 10");
}

#[tokio::test]
async fn a_limiter_without_a_rate_never_grants_tokens_but_a_zero_request_is_free() {
    let limiter = new_limiter(0.0, 10);
    let error = limiter.wait_n(&CancellationToken::new(), 1).await.unwrap_err();
    assert_eq!(error.to_string(), "rate: Wait(n=1) would exceed context deadline");
    limiter.wait_n(&CancellationToken::new(), 0).await.unwrap();
}

#[tokio::test]
async fn waiting_for_tokens_takes_the_time_they_need() {
    let limiter = new_limiter(1000.0, 100);
    let start = std::time::Instant::now();
    limiter.wait_n(&CancellationToken::new(), 100).await.unwrap();
    limiter.wait_n(&CancellationToken::new(), 100).await.unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_millis(80), "the second hundred tokens need a tenth of a second");
}

#[tokio::test]
async fn a_canceled_wait_gives_its_tokens_back() {
    let limiter = std::sync::Arc::new(new_limiter(1.0, 10));
    limiter.wait_n(&CancellationToken::new(), 10).await.unwrap();
    let ctx = CancellationToken::new();
    let waiter = {
        let (limiter, ctx) = (limiter.clone(), ctx.clone());
        tokio::spawn(async move { limiter.wait_n(&ctx, 5).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    ctx.cancel();
    assert_eq!(waiter.await.unwrap().unwrap_err().to_string(), "context canceled");
    assert!(limiter.tokens() >= 0.0, "the reservation is undone");
}

fn photos() -> BucketOptions {
    BucketOptions { name: "photos".into(), replication_arn: "arn".into() }
}

fn reported(monitor: &Monitor) -> bool {
    monitor.get_report(&select_buckets(Vec::new())).bucket_stats.contains_key(&photos())
}

#[test]
fn bucket_measurements_use_each_finished_window_and_ignore_stale_samples() {
    use s3lite_kernel::internal::bucket::bandwidth::BucketMeasurement;
    use std::time::{Duration, Instant};

    let zero = Instant::now();
    let bucket = BucketMeasurement::default();
    bucket.increment_bytes(200);
    bucket.update_exponential_moving_average(zero);
    assert_eq!(bucket.get_exp_moving_avg_bytes_per_second(), 0.0);
    bucket.update_exponential_moving_average(zero + Duration::from_secs(2));
    assert_eq!(bucket.get_exp_moving_avg_bytes_per_second(), 100.0);
    bucket.increment_bytes(400);
    bucket.update_exponential_moving_average(zero + Duration::from_secs(4));
    assert_eq!(bucket.get_exp_moving_avg_bytes_per_second(), 190.0);
    bucket.update_exponential_moving_average(zero + Duration::from_secs(3));
    assert_eq!(bucket.get_exp_moving_avg_bytes_per_second(), 190.0);
}

#[tokio::test]
async fn a_requested_bucket_is_the_only_bandwidth_report_entry() {
    let ctx = CancellationToken::new();
    let monitor = new_monitor(ctx.clone(), 2);
    let archives = BucketOptions { name: "archives".into(), replication_arn: "arn".into() };
    for bucket in [&photos(), &archives] {
        monitor.init(bucket);
        monitor.set_bandwidth_limit(&bucket.name, &bucket.replication_arn, 200);
    }
    let report = monitor.get_report(&select_buckets(vec!["archives".into()]));
    assert_eq!(report.bucket_stats.len(), 1);
    assert_eq!(report.bucket_stats[&archives].limit_in_bytes_per_second, 200);
    ctx.cancel();
}

#[tokio::test]
async fn a_bucket_is_reported_only_while_it_is_both_measured_and_throttled() {
    let monitor = new_monitor(CancellationToken::new(), 2);
    monitor.update_measurement(&photos(), 10);
    monitor.init(&photos());
    assert!(!reported(&monitor), "a measured bucket without a limit is not reported");
    monitor.set_bandwidth_limit("photos", "arn", 100);
    assert!(reported(&monitor));
    assert_eq!(monitor.get_report(&select_buckets(Vec::new())).bucket_stats[&photos()].limit_in_bytes_per_second, 100);

    monitor.delete_bucket("photos");
    assert!(!monitor.is_throttled("photos", "arn") && !reported(&monitor));
    monitor.update_measurement(&photos(), 5);
    assert!(!reported(&monitor), "the measurement starts again but the limit is gone");
}

#[tokio::test]
async fn a_second_limit_replaces_the_first_for_the_readers_that_hold_the_throttle() {
    let monitor = new_monitor(CancellationToken::new(), 2);
    monitor.set_bandwidth_limit("photos", "arn", 100);
    let held = monitor.throttle(&photos()).unwrap();
    monitor.set_bandwidth_limit("photos", "arn", 400);
    assert_eq!(held.read().node_bandwidth_per_sec, 200, "the limit is shared by the nodes");
    assert!(std::sync::Arc::ptr_eq(&held, &monitor.throttle(&photos()).unwrap()));
    monitor.delete_bucket_throttle("photos", "arn");
    assert!(monitor.throttle(&photos()).is_none());
}
