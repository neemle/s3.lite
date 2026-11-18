//! The wire form of the metrics a site hands to the other nodes (the grid call that gathers them).
use super::*;
use s3lite_time::Timestamp;
use std::time::Duration;

fn summary() -> SRMetricsSummary {
    let metric = SRMetric {
        deployment_id: "dep-2".to_string(),
        endpoint: "http://site2.example.com:9000".to_string(),
        total_downtime: Duration::from_secs(5),
        last_online: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        online: true,
        replicated_size: 4096,
        replicated_count: 3,
        ..Default::default()
    };
    let mut summary = SRMetricsSummary { replica_size: 100, replica_count: 2, uptime: 77, ..Default::default() };
    summary.metrics.insert("dep-2".to_string(), metric);
    summary
}

#[test]
fn the_summary_survives_the_trip() {
    let original = summary();
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let mut back = SRMetricsSummary::default();
    let rest = back.unmarshal_msg(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&original).unwrap());
    assert_eq!(back.metrics["dep-2"].replicated_size, 4096);
}

#[test]
fn a_summary_that_is_cut_short_is_refused() {
    let bytes = summary().marshal_msg(Vec::new()).unwrap();
    for length in [0, 1, bytes.len() / 3, bytes.len() / 2, bytes.len() - 1] {
        assert!(SRMetricsSummary::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "FromTheFuture");
    bytes = msgp::append_int64(bytes, 1);
    bytes = msgp::append_string(bytes, "Uptime");
    bytes = msgp::append_int64(bytes, 9);
    let mut back = SRMetricsSummary::default();
    back.unmarshal_msg(&bytes).unwrap();
    assert_eq!(back.uptime, 9);
    let mut metric_bytes = msgp::append_map_header(Vec::new(), 2);
    metric_bytes = msgp::append_string(metric_bytes, "FromTheFuture");
    metric_bytes = msgp::append_bool(metric_bytes, true);
    metric_bytes = msgp::append_string(metric_bytes, "Online");
    metric_bytes = msgp::append_bool(metric_bytes, true);
    let mut metric = SRMetric::default();
    metric.unmarshal_msg(&metric_bytes).unwrap();
    assert!(metric.online);
}

#[test]
fn a_summary_of_the_wrong_shape_is_refused() {
    assert!(SRMetricsSummary::default().unmarshal_msg(&msgp::append_int64(Vec::new(), 1)).is_err());
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "Metrics");
    bytes = msgp::append_int64(bytes, 1);
    assert!(SRMetricsSummary::default().unmarshal_msg(&bytes).is_err());
    assert!(SRMetric::default().unmarshal_msg(&msgp::append_int64(Vec::new(), 1)).is_err());
}
