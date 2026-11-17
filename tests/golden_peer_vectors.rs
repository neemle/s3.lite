//! Peer REST payloads captured from the real Go implementation (DOS-83 oracle): tests/fixtures/go_oracle/peer_vectors.json is
//! written by scripts/go_oracle/go/zz_oracle_peer_test.go (compiled into package cmd of go-src with `go test -overlay`):
//!   * getBandwidthRPC   *bandwidth.BucketBandwidthReport - the generated msgp code writes an EMPTY map (0x80), whatever the report
//!                       holds, and skips every key it reads;
//!   * getResourceMetricsRPC / getPeerMetricsRPC  *grid.Array[*MetricV2] - msgp, nil array is msgp nil;
//!   * getMetricsRPC     grid.JSON[realtimeMetrics] - the JSON text of the struct.
use serde_json::Value;
use s3lite_api::cmd::*;
use s3lite_api::internal::bucket::bandwidth::{BucketBandwidthReport, BucketOptions, Details};
use s3lite_api::internal::grid::{NewArrayOf, RoundTripper};
use std::borrow::Cow;
use std::collections::HashMap;

const VECTORS: &str = include_str!("fixtures/go_oracle/peer_vectors.json");

fn vec_bytes(name: &str) -> Vec<u8> {
    let v: Value = serde_json::from_str(VECTORS).unwrap();
    hex::decode(v[name].as_str().unwrap_or_else(|| panic!("vector {} missing", name))).unwrap()
}

fn metric() -> MetricV2 {
    let s = |k: &str, v: &str| (k.to_string(), v.to_string());
    MetricV2 {
        Description: MetricDescription {
            Namespace: Cow::Borrowed("minio"),
            Subsystem: Cow::Borrowed("system_process"),
            Name: Cow::Borrowed("cpu_total_seconds"),
            Help: "Total user and system CPU time spent in seconds.".to_string(),
            Type: counterMetric,
        },
        StaticLabels: HashMap::from([s("server", "node1:9000")]),
        Value: 12.5,
        VariableLabels: HashMap::from([s("drive", "/data1")]),
        HistogramBucketLabel: "range".to_string(),
        Histogram: HashMap::from([("0-1024".to_string(), 7u64)]),
    }
}

/// The report is written as an empty map and anything in a map is skipped on read.
#[test]
fn bucket_bandwidth_report_is_the_empty_msgp_map_of_go() {
    let mut rpt = BucketReport::default();
    rpt.BucketStats.insert(
        BucketOptions { Name: "bkt".into(), ReplicationARN: "arn:minio:replication::id:bkt".into() },
        Details { LimitInBytesPerSecond: 1_048_576, CurrentBandwidthInBytesPerSecond: 12345.5 },
    );
    for (name, r) in [("BucketBandwidthReport", &rpt), ("BucketBandwidthReport_empty", &BucketReport::default())] {
        assert_eq!(RoundTripper::MarshalMsg(r, Vec::new()).unwrap(), vec_bytes(name), "{}", name);
    }
    // a Go payload (and a map a future Go writes) decodes without error and leaves the trailing bytes alone
    let mut dec = BucketReport::default();
    let rest = RoundTripper::UnmarshalMsg(&mut dec, &[0x80, 0xc0]).unwrap();
    assert_eq!(rest, &[0xc0]);
    let rest = RoundTripper::UnmarshalMsg(&mut dec, &[0x81, 0xa1, b'k', 0x92, 0x01, 0x02, 0xc3]).unwrap();
    assert_eq!(rest, &[0xc3]);
}

type BucketReport = BucketBandwidthReport;

#[test]
fn metric_v2_msgp_is_what_go_writes() {
    let go = vec_bytes("MetricV2");
    assert_eq!(metric().MarshalMsg(Vec::new()).unwrap(), go);
    let mut back = MetricV2::default();
    assert!(back.UnmarshalMsg(&go).unwrap().is_empty());
    assert_eq!(back.Value, 12.5);
}

#[test]
fn array_of_metric_v2_matches_go() {
    let go = vec_bytes("ArrayMetricV2");
    let second = MetricV2 {
        Description: MetricDescription {
            Namespace: Cow::Borrowed("minio"),
            Name: Cow::Borrowed("x"),
            Type: gaugeMetric,
            ..Default::default()
        },
        ..Default::default()
    };
    let ao = NewArrayOf(MetricV2::default);
    let mut arr = ao.New();
    arr.Append(vec![metric(), second]);
    assert_eq!(arr.MarshalMsg(Vec::new()).unwrap(), go);
    let mut dec = ao.New();
    assert!(dec.UnmarshalMsg(&go).unwrap().is_empty());
    assert_eq!(dec.Value().len(), 2);
    // the nil array
    let nil = vec_bytes("ArrayMetricV2_nil");
    assert_eq!(nil, vec![0xc0]);
    assert_eq!(ao.New().MarshalMsg(Vec::new()).unwrap(), nil);
}

/// grid.JSON[realtimeMetrics]: what Go's json.Marshal wrote must read back and write the same JSON text.
#[test]
fn realtime_metrics_json_is_the_go_text() {
    let go = String::from_utf8(vec_bytes("realtimeMetrics_json")).unwrap();
    let m: realtimeMetrics = serde_json::from_str(&go).unwrap();
    let rust = serde_json::to_string(&m).unwrap();
    assert_eq!(rust, go);
}
