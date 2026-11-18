//! `internal::bucket::bandwidth`: per-bucket replication throttling, measurement and the report.
use s3lite_kernel::internal::bucket::bandwidth::*;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

fn opts(bucket: &str, arn: &str) -> BucketOptions {
    BucketOptions { name: bucket.to_string(), replication_arn: arn.to_string() }
}

fn reader(m: &Arc<Monitor>, o: &BucketOptions, data: Vec<u8>, header: isize) -> MonitoredReader {
    let ro = MonitorReaderOptions { bucket_options: o.clone(), header_size: header };
    new_monitored_reader(CancellationToken::new(), m.clone(), Box::new(std::io::Cursor::new(data)), ro)
}

async fn drain(r: &mut MonitoredReader) -> usize {
    let mut total = 0;
    let mut buffer = [0u8; 1024];
    loop {
        match tokio::io::AsyncReadExt::read(r, &mut buffer).await.expect("a monitored read does not fail") {
            0 => return total,
            n => total += n,
        }
    }
}

#[tokio::test]
async fn limits_are_split_across_nodes_and_can_be_removed() {
    let m = new_monitor(CancellationToken::new(), 4);
    assert!(!m.is_throttled("photos", "arn:1"));
    m.set_bandwidth_limit("photos", "arn:1", 4_000_000);
    m.set_bandwidth_limit("photos", "arn:2", 8_000_000);
    m.set_bandwidth_limit("docs", "arn:1", 400_000);
    assert!(m.is_throttled("photos", "arn:1") && m.is_throttled("docs", "arn:1"));
    assert_eq!(m.throttle(&opts("photos", "arn:1")).unwrap().read().node_bandwidth_per_sec, 1_000_000);
    m.delete_bucket_throttle("photos", "arn:1");
    assert!(!m.is_throttled("photos", "arn:1") && m.is_throttled("photos", "arn:2"));
    m.delete_bucket("photos");
    assert!(!m.is_throttled("photos", "arn:2") && m.is_throttled("docs", "arn:1"), "other buckets are untouched");
    assert!(m.throttle(&opts("photos", "arn:2")).is_none());
}

#[tokio::test]
async fn an_unthrottled_reader_passes_everything_through_then_ends() {
    let m = new_monitor(CancellationToken::new(), 1);
    let mut r = reader(&m, &opts("b", "a"), vec![7u8; 3000], 0);
    assert_eq!(drain(&mut r).await, 3000);
}

#[tokio::test]
async fn a_throttled_reader_delivers_the_data_and_feeds_the_report() {
    let m = new_monitor(CancellationToken::new(), 2);
    m.set_bandwidth_limit("b", "a", 20_000_000);
    let o = opts("b", "a");
    let mut r = reader(&m, &o, vec![1u8; 5000], 0);
    assert_eq!(drain(&mut r).await, 5000);
    assert_eq!(tokio::io::AsyncReadExt::read(&mut r, &mut [0u8; 8]).await.unwrap(), 0, "the end of the stream stays the end");
    let report = m.get_report(&select_buckets(vec![]));
    let d = report.bucket_stats.get(&o).expect("the throttled bucket is reported");
    assert_eq!(d.limit_in_bytes_per_second, 20_000_000, "per node limit times node count");
    m.update_moving_avg();
    assert!(m.get_report(&select_buckets(vec!["b".to_string()])).bucket_stats.contains_key(&o));
}

#[tokio::test]
async fn the_header_counts_against_the_budget_before_the_payload() {
    let m = new_monitor(CancellationToken::new(), 1);
    m.set_bandwidth_limit("b", "a", 10_000_000);
    let mut r = reader(&m, &opts("b", "a"), vec![2u8; 100], 40);
    assert_eq!(drain(&mut r).await, 100, "all payload bytes arrive although a 40 byte header was budgeted");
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
    let m = new_bucket_measurement(start);
    m.increment_bytes(1000);
    m.update_exponential_moving_average(start + std::time::Duration::from_secs(1));
    assert_eq!(m.get_exp_moving_avg_bytes_per_second(), 1000.0);
    m.increment_bytes(3000);
    m.update_exponential_moving_average(start + std::time::Duration::from_secs(2));
    assert_eq!(m.get_exp_moving_avg_bytes_per_second(), exponential_moving_average(BETA_BUCKET, 1000.0, 3000.0));
    assert!((m.get_exp_moving_avg_bytes_per_second() - 2800.0).abs() < 1e-9, "0.9 * 3000 + 0.1 * 1000");
    m.update_exponential_moving_average(start);
    assert!((m.get_exp_moving_avg_bytes_per_second() - 2800.0).abs() < 1e-9, "an end before the start changes nothing");
}

#[test]
fn the_report_has_the_wire_field_names() {
    let d = Details { limit_in_bytes_per_second: 5, current_bandwidth_in_bytes_per_second: 1.5 };
    assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"limitInBits":5,"currentBandwidth":1.5}"#);
}
