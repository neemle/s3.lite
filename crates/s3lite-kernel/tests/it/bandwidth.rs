//! `internal::bucket::bandwidth`: per-bucket replication throttling, measurement and the report.
use s3lite_kernel::internal::bucket::bandwidth::{
    BETA_BUCKET, BucketOptions, Details, Monitor, MonitorReaderOptions, MonitoredReader,
    exponential_moving_average, monitor, new_bucket_measurement, new_monitor, new_monitored_reader,
    select_buckets,
};
use base64::Engine as _;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

fn opts(bucket: &str, arn: &str) -> BucketOptions {
    BucketOptions { name: bucket.to_string(), replication_arn: arn.to_string() }
}

fn reader(monitor: &Arc<Monitor>, bucket_options: &BucketOptions, data: Vec<u8>, header: isize) -> MonitoredReader {
    let ro = MonitorReaderOptions { bucket_options: bucket_options.clone(), header_size: header };
    new_monitored_reader(CancellationToken::new(), monitor.clone(), Box::new(std::io::Cursor::new(data)), ro)
}

async fn drain(monitored_reader: &mut MonitoredReader) -> usize {
    let mut total = 0;
    let mut buffer = [0u8; 1024];
    loop {
        match tokio::io::AsyncReadExt::read(monitored_reader, &mut buffer).await.expect("a monitored read does not fail") {
            0 => return total,
            n => total += n,
        }
    }
}

#[tokio::test]
async fn limits_are_split_across_nodes_and_can_be_removed() {
    let monitor = new_monitor(CancellationToken::new(), 4);
    assert!(!monitor.is_throttled("photos", "arn:1"));
    monitor.set_bandwidth_limit("photos", "arn:1", 4_000_000);
    monitor.set_bandwidth_limit("photos", "arn:2", 8_000_000);
    monitor.set_bandwidth_limit("docs", "arn:1", 400_000);
    assert!(monitor.is_throttled("photos", "arn:1") && monitor.is_throttled("docs", "arn:1"));
    assert_eq!(monitor.throttle(&opts("photos", "arn:1")).unwrap().read().node_bandwidth_per_sec, 1_000_000);
    monitor.delete_bucket_throttle("photos", "arn:1");
    assert!(!monitor.is_throttled("photos", "arn:1") && monitor.is_throttled("photos", "arn:2"));
    monitor.delete_bucket("photos");
    assert!(!monitor.is_throttled("photos", "arn:2") && monitor.is_throttled("docs", "arn:1"), "other buckets are untouched");
    assert!(monitor.throttle(&opts("photos", "arn:2")).is_none());
}

#[tokio::test]
async fn an_unthrottled_reader_passes_everything_through_then_ends() {
    let monitor = new_monitor(CancellationToken::new(), 1);
    let mut monitored_reader = reader(&monitor, &opts("b", "a"), vec![7u8; 3000], 0);
    assert_eq!(drain(&mut monitored_reader).await, 3000);
}

#[tokio::test]
async fn a_throttled_reader_delivers_the_data_and_feeds_the_report() {
    let monitor = new_monitor(CancellationToken::new(), 2);
    monitor.set_bandwidth_limit("b", "a", 20_000_000);
    let bucket_options = opts("b", "a");
    let mut monitored_reader = reader(&monitor, &bucket_options, vec![1u8; 5000], 0);
    assert_eq!(drain(&mut monitored_reader).await, 5000);
    assert_eq!(tokio::io::AsyncReadExt::read(&mut monitored_reader, &mut [0u8; 8]).await.unwrap(), 0, "the end of the stream stays the end");
    let report = monitor.get_report(&select_buckets(vec![]));
    let bucket_stats = report.bucket_stats.get(&bucket_options).expect("the throttled bucket is reported");
    assert_eq!(bucket_stats.limit_in_bytes_per_second, 20_000_000, "per node limit times node count");
    monitor.update_moving_avg();
    assert!(monitor.get_report(&select_buckets(vec!["b".to_string()])).bucket_stats.contains_key(&bucket_options));
}

#[tokio::test]
async fn the_header_counts_against_the_budget_before_the_payload() {
    let monitor = new_monitor(CancellationToken::new(), 1);
    monitor.set_bandwidth_limit("b", "a", 10_000_000);
    let mut monitored_reader = reader(&monitor, &opts("b", "a"), vec![2u8; 100], 40);
    assert_eq!(drain(&mut monitored_reader).await, 100, "all payload bytes arrive although a 40 byte header was budgeted");
}

#[test]
fn bucket_selection_is_all_or_a_list() {
    let all = select_buckets(vec![]);
    assert!(all("x") && all(""));
    let some = select_buckets(vec!["a".to_string(), "b".to_string()]);
    assert!(some("a") && some("b") && !some("c"));
}

#[test]
fn the_moving_average_starts_at_the_first_window_and_then_smooths() {
    let start = Instant::now();
    let bucket_measurement = new_bucket_measurement(start);
    bucket_measurement.increment_bytes(1000);
    bucket_measurement.update_exponential_moving_average(start + std::time::Duration::from_secs(1));
    assert_eq!(bucket_measurement.get_exp_moving_avg_bytes_per_second(), 1000.0);
    bucket_measurement.increment_bytes(3000);
    bucket_measurement.update_exponential_moving_average(start + std::time::Duration::from_secs(2));
    assert_eq!(bucket_measurement.get_exp_moving_avg_bytes_per_second(), exponential_moving_average(BETA_BUCKET, 1000.0, 3000.0));
    assert!((bucket_measurement.get_exp_moving_avg_bytes_per_second() - 2800.0).abs() < 1e-9, "0.9 * 3000 + 0.1 * 1000");
    bucket_measurement.update_exponential_moving_average(start);
    assert!((bucket_measurement.get_exp_moving_avg_bytes_per_second() - 2800.0).abs() < 1e-9, "an end before the start changes nothing");
}

#[test]
fn the_report_has_the_wire_field_names() {
    let details = Details { limit_in_bytes_per_second: 5, current_bandwidth_in_bytes_per_second: 1.5 };
    assert_eq!(serde_json::to_string(&details).unwrap(), r#"{"limitInBits":5,"currentBandwidth":1.5}"#);
}

/// A source that fails.
struct FailingSource;

impl tokio::io::AsyncRead for FailingSource {
    fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("source failed")))
    }
}

/// A source that is not ready on its first poll and then yields one byte.
struct StutteringSource {
    stuttered: bool,
}

impl tokio::io::AsyncRead for StutteringSource {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if !self.stuttered {
            self.stuttered = true;
            cx.waker().wake_by_ref();
            return std::task::Poll::Pending;
        }
        buffer.put_slice(&[7]);
        std::task::Poll::Ready(Ok(()))
    }
}

fn throttled(limit: i64, source: Box<dyn tokio::io::AsyncRead + Send + Unpin>, ctx: CancellationToken) -> MonitoredReader {
    let monitor = new_monitor(CancellationToken::new(), 1);
    monitor.set_bandwidth_limit("b", "a", limit);
    new_monitored_reader(ctx, monitor, source, MonitorReaderOptions { bucket_options: opts("b", "a"), header_size: 0 })
}

#[tokio::test]
async fn a_failing_source_fails_this_read_and_every_later_one() {
    let mut monitored_reader = throttled(1_000_000, Box::new(FailingSource), CancellationToken::new());
    let mut buffer = [0u8; 8];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut monitored_reader, &mut buffer).await.unwrap_err().to_string(), "source failed");
    assert!(tokio::io::AsyncReadExt::read(&mut monitored_reader, &mut buffer).await.is_err(), "the failure is remembered");
}

#[tokio::test]
async fn a_read_that_waits_for_tokens_fails_when_the_request_is_canceled() {
    let ctx = CancellationToken::new();
    let mut monitored_reader = throttled(10, Box::new(std::io::Cursor::new(vec![0u8; 100])), ctx.clone());
    let mut buffer = [0u8; 10];
    tokio::io::AsyncReadExt::read_exact(&mut monitored_reader, &mut buffer).await.unwrap();
    ctx.cancel();
    assert_eq!(tokio::io::AsyncReadExt::read(&mut monitored_reader, &mut buffer).await.unwrap_err().to_string(), "context canceled");
}

#[tokio::test]
async fn a_source_that_is_not_ready_keeps_the_read_in_its_phase_until_it_is() {
    let mut monitored_reader = throttled(1_000_000, Box::new(StutteringSource { stuttered: false }), CancellationToken::new());
    let mut buffer = [0u8; 8];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut monitored_reader, &mut buffer).await.unwrap(), 1);
    assert_eq!(buffer[0], 7);
}

#[tokio::test]
async fn a_bucket_that_was_measured_but_lost_its_limit_is_not_reported() {
    let monitor = new_monitor(CancellationToken::new(), 1);
    monitor.set_bandwidth_limit("b", "a", 20_000_000);
    let mut monitored_reader = reader(&monitor, &opts("b", "a"), vec![1u8; 100], 0);
    assert_eq!(drain(&mut monitored_reader).await, 100);
    assert!(monitor.get_report(&select_buckets(vec![])).bucket_stats.contains_key(&opts("b", "a")));
    monitor.delete_bucket_throttle("b", "a");
    monitor.init(&opts("b", "a"));
    assert!(monitor.get_report(&select_buckets(vec![])).bucket_stats.is_empty(), "measured, but no limit is left");
}
