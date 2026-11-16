//! `internal::bucket::bandwidth`: per-bucket replication throttling, measurement and the report.
use s3lite_kernel::internal::bucket::bandwidth::*;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

fn opts(bucket: &str, arn: &str) -> BucketOptions {
    BucketOptions { Name: bucket.to_string(), ReplicationARN: arn.to_string() }
}

fn reader(m: &Arc<Monitor>, o: &BucketOptions, data: Vec<u8>, header: isize) -> MonitoredReader {
    let ro = MonitorReaderOptions { BucketOptions: o.clone(), HeaderSize: header };
    NewMonitoredReader(CancellationToken::new(), m.clone(), Box::new(std::io::Cursor::new(data)), ro)
}

async fn drain(r: &mut MonitoredReader) -> usize {
    let mut total = 0;
    let mut buf = [0u8; 1024];
    loop {
        match tokio::io::AsyncReadExt::read(r, &mut buf).await.expect("a monitored read does not fail") {
            0 => return total,
            n => total += n,
        }
    }
}

#[tokio::test]
async fn limits_are_split_across_nodes_and_can_be_removed() {
    let m = NewMonitor(CancellationToken::new(), 4);
    assert!(!m.IsThrottled("photos", "arn:1"));
    m.SetBandwidthLimit("photos", "arn:1", 4_000_000);
    m.SetBandwidthLimit("photos", "arn:2", 8_000_000);
    m.SetBandwidthLimit("docs", "arn:1", 400_000);
    assert!(m.IsThrottled("photos", "arn:1") && m.IsThrottled("docs", "arn:1"));
    assert_eq!(m.throttle(&opts("photos", "arn:1")).unwrap().read().NodeBandwidthPerSec, 1_000_000);
    m.DeleteBucketThrottle("photos", "arn:1");
    assert!(!m.IsThrottled("photos", "arn:1") && m.IsThrottled("photos", "arn:2"));
    m.DeleteBucket("photos");
    assert!(!m.IsThrottled("photos", "arn:2") && m.IsThrottled("docs", "arn:1"), "other buckets are untouched");
    assert!(m.throttle(&opts("photos", "arn:2")).is_none());
}

#[tokio::test]
async fn an_unthrottled_reader_passes_everything_through_then_ends() {
    let m = NewMonitor(CancellationToken::new(), 1);
    let mut r = reader(&m, &opts("b", "a"), vec![7u8; 3000], 0);
    assert_eq!(drain(&mut r).await, 3000);
}

#[tokio::test]
async fn a_throttled_reader_delivers_the_data_and_feeds_the_report() {
    let m = NewMonitor(CancellationToken::new(), 2);
    m.SetBandwidthLimit("b", "a", 20_000_000);
    let o = opts("b", "a");
    let mut r = reader(&m, &o, vec![1u8; 5000], 0);
    assert_eq!(drain(&mut r).await, 5000);
    assert_eq!(tokio::io::AsyncReadExt::read(&mut r, &mut [0u8; 8]).await.unwrap(), 0, "the end of the stream stays the end");
    let report = m.GetReport(&SelectBuckets(vec![]));
    let d = report.BucketStats.get(&o).expect("the throttled bucket is reported");
    assert_eq!(d.LimitInBytesPerSecond, 20_000_000, "per node limit times node count");
    m.updateMovingAvg();
    assert!(m.GetReport(&SelectBuckets(vec!["b".to_string()])).BucketStats.contains_key(&o));
}

#[tokio::test]
async fn the_header_counts_against_the_budget_before_the_payload() {
    let m = NewMonitor(CancellationToken::new(), 1);
    m.SetBandwidthLimit("b", "a", 10_000_000);
    let mut r = reader(&m, &opts("b", "a"), vec![2u8; 100], 40);
    assert_eq!(drain(&mut r).await, 100, "all payload bytes arrive although a 40 byte header was budgeted");
}

#[test]
fn bucket_selection_is_all_or_a_list() {
    let all = SelectBuckets(vec![]);
    assert!(all("x") && all(""));
    let some = SelectBuckets(vec!["a".to_string(), "b".to_string()]);
    assert!(some("a") && some("b") && !some("c"));
}

#[test]
fn the_moving_average_starts_at_the_first_window_and_then_smooths() {
    let start = Instant::now();
    let m = newBucketMeasurement(start);
    m.incrementBytes(1000);
    m.updateExponentialMovingAverage(start + std::time::Duration::from_secs(1));
    assert_eq!(m.getExpMovingAvgBytesPerSecond(), 1000.0);
    m.incrementBytes(3000);
    m.updateExponentialMovingAverage(start + std::time::Duration::from_secs(2));
    assert_eq!(m.getExpMovingAvgBytesPerSecond(), exponentialMovingAverage(betaBucket, 1000.0, 3000.0));
    assert!((m.getExpMovingAvgBytesPerSecond() - 2800.0).abs() < 1e-9, "0.9 * 3000 + 0.1 * 1000");
    m.updateExponentialMovingAverage(start);
    assert!((m.getExpMovingAvgBytesPerSecond() - 2800.0).abs() < 1e-9, "an end before the start changes nothing");
}

#[test]
fn the_report_has_the_wire_field_names() {
    let d = Details { LimitInBytesPerSecond: 5, CurrentBandwidthInBytesPerSecond: 1.5 };
    assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"limitInBits":5,"currentBandwidth":1.5}"#);
}
