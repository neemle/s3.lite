//! Peer REST payloads captured from the reference implementation (DOS-83 oracle): tests/fixtures/reference_oracle/peer_vectors.json
//! is written by the oracle program in scripts/reference_oracle/programs/ (compiled into package cmd of the reference tree with a test
//! overlay):
//!   * getBandwidthRPC   *bandwidth.BucketBandwidthReport - the generated msgp code writes an EMPTY map (0x80), whatever the report
//!                       holds, and skips every key it reads;
//!   * getResourceMetricsRPC / getPeerMetricsRPC  *grid.Array[*MetricV2] - msgp, nil array is msgp nil;
//!   * getMetricsRPC     grid.JSON[realtimeMetrics] - the JSON text of the struct.
use serde_json::Value;
use s3lite_api::cmd::*;
use s3lite_api::internal::bucket::bandwidth::{BucketBandwidthReport, BucketOptions, Details};
use s3lite_api::internal::grid::{new_array_of, RoundTripper};
use std::borrow::Cow;
use std::collections::HashMap;

#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;

const VECTORS: &str = include_str!("fixtures/reference_oracle/peer_vectors.json");

fn vec_bytes(name: &str) -> Vec<u8> {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    hex::decode(vectors[name].as_str().unwrap_or_else(|| panic!("vector {} missing", name))).unwrap()
}

fn metric() -> MetricV2 {
    let pair = |k: &str, pair_value: &str| (k.to_string(), pair_value.to_string());
    MetricV2 {
        description: MetricDescription {
            namespace: Cow::Owned(vendor_fixture::compat_vendor_name()),
            subsystem: Cow::Borrowed("system_process"),
            name: Cow::Borrowed("cpu_total_seconds"),
            help: "Total user and system CPU time spent in seconds.".to_string(),
            type_: COUNTER_METRIC,
        },
        static_labels: HashMap::from([pair("server", "node1:9000")]),
        value: 12.5,
        variable_labels: HashMap::from([pair("drive", "/data1")]),
        histogram_bucket_label: "range".to_string(),
        histogram: HashMap::from([("0-1024".to_string(), 7u64)]),
    }
}

/// The report is written as an empty map and anything in a map is skipped on read.
#[test]
fn bucket_bandwidth_report_is_the_empty_msgp_map_of_reference() {
    let mut rpt = BucketReport::default();
    rpt.bucket_stats.insert(
        BucketOptions { name: "bkt".into(), replication_arn: format!("{}replication::id:bkt", vendor_fixture::expect("arn_prefix")) },
        Details { limit_in_bytes_per_second: 1_048_576, current_bandwidth_in_bytes_per_second: 12345.5 },
    );
    for (name, report) in [("BucketBandwidthReport", &rpt), ("BucketBandwidthReport_empty", &BucketReport::default())] {
        assert_eq!(RoundTripper::marshal_msg(report, Vec::new()).unwrap(), vec_bytes(name), "{}", name);
    }
    // a reference payload (and a map a future the reference writes) decodes without error and leaves the
    // trailing bytes alone
    let mut dec = BucketReport::default();
    let rest = RoundTripper::unmarshal_msg(&mut dec, &[0x80, 0xc0]).unwrap();
    assert_eq!(rest, &[0xc0]);
    let rest = RoundTripper::unmarshal_msg(&mut dec, &[0x81, 0xa1, b'k', 0x92, 0x01, 0x02, 0xc3]).unwrap();
    assert_eq!(rest, &[0xc3]);
}

type BucketReport = BucketBandwidthReport;

#[test]
fn metric_v2_msgp_is_what_reference_writes() {
    let reference = vec_bytes("MetricV2");
    assert_eq!(metric().marshal_msg(Vec::new()).unwrap(), reference);
    let mut back = MetricV2::default();
    assert!(back.unmarshal_msg(&reference).unwrap().is_empty());
    assert_eq!(back.value, 12.5);
}

#[test]
fn array_of_metric_v2_matches_the_reference() {
    let reference = vec_bytes("ArrayMetricV2");
    let second = MetricV2 {
        description: MetricDescription {
            namespace: Cow::Owned(vendor_fixture::compat_vendor_name()),
            name: Cow::Borrowed("x"),
            type_: GAUGE_METRIC,
            ..Default::default()
        },
        ..Default::default()
    };
    let ao = new_array_of(MetricV2::default);
    let mut arr = ao.new();
    arr.append(vec![metric(), second]);
    assert_eq!(arr.marshal_msg(Vec::new()).unwrap(), reference);
    let mut dec = ao.new();
    assert!(dec.unmarshal_msg(&reference).unwrap().is_empty());
    assert_eq!(dec.value().len(), 2);
    // the nil array
    let nil = vec_bytes("ArrayMetricV2_nil");
    assert_eq!(nil, vec![0xc0]);
    assert_eq!(ao.new().marshal_msg(Vec::new()).unwrap(), nil);
}

/// grid.JSON[realtimeMetrics]: what json.Marshal wrote must read back and write the same JSON text.
#[test]
fn realtime_metrics_json_is_the_reference_text() {
    let reference = String::from_utf8(vec_bytes("realtimeMetrics_json")).unwrap();
    let metrics: RealtimeMetrics = serde_json::from_str(&reference).unwrap();
    let rust = serde_json::to_string(&metrics).unwrap();
    assert_eq!(rust, reference);
}
