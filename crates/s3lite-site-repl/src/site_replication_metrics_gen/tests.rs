//! The wire form of the metrics a site hands to the other nodes (the grid call that gathers them).
use s3lite_service_core::cmd::ReplStat;
use s3lite_service_core::cmd::SRMetric;
use s3lite_service_core::cmd::SRMetricsSummary;
use s3lite_service_core::cmd::SRStats;
use s3lite_service_core::cmd::SRStatus;
use anyhow::anyhow;
use s3lite_types::reloc::replication::new_xfer_stats;
use s3lite_time::Timestamp;
use s3lite_admin_types as admin_types;
use parking_lot::RwLock as PLRwLock;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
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

/// The names of the fields of an encoded map, in the order they are written.
fn field_names(bytes: &[u8]) -> Vec<String> {
    let (count, mut rest) = msgp::read_map_header_bytes(bytes).unwrap();
    let mut names = Vec::new();
    for _ in 0..count {
        let (name, after_name) = msgp::read_string_bytes(rest).unwrap();
        names.push(name);
        rest = msgp::skip(after_name).unwrap();
    }
    assert!(rest.is_empty());
    names
}

fn completed_transfer(size: i64, endpoint: &str) -> ReplStat {
    ReplStat { completed: true, transfer_size: size, transfer_duration: Duration::from_millis(40), endpoint: endpoint.to_string(), secure: true, ..Default::default() }
}

fn failed_transfer(size: i64) -> ReplStat {
    ReplStat { failed: true, transfer_size: size, err: Some(anyhow!("connection reset")), ..Default::default() }
}

fn new_stats() -> SRStats {
    SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    }
}

/// Statistics of two targets: one that took a large and a small transfer, one that only failed.
fn busy_stats() -> SRStats {
    let stats = new_stats();
    stats.replica_size.store(100, Ordering::SeqCst);
    stats.replica_count.store(2, Ordering::SeqCst);
    stats.update(&completed_transfer(1 << 20, "site2.example.com:9000"), "dep-2");
    stats.update(&completed_transfer(512, "site2.example.com:9000"), "dep-2");
    stats.update(&failed_transfer(7), "dep-3");
    stats
}

fn metric() -> SRMetric {
    let mut metric = SRMetric {
        deployment_id: "dep-2".to_string(),
        endpoint: "http://site2.example.com:9000".to_string(),
        total_downtime: Duration::from_millis(1500),
        last_online: Timestamp::from_unix(1_700_000_000, 123_000_000).unwrap(),
        online: true,
        latency: admin_types::LatencyStat { curr: Duration::from_millis(3), avg: Duration::from_millis(4), max: Duration::from_millis(9) },
        replicated_size: 4096,
        replicated_count: 3,
        ..Default::default()
    };
    metric.failed.totals.count = 2.0;
    metric.failed.totals.bytes = 77;
    metric.failed.last_hour.count = 1.0;
    metric.failed.err_counts.insert("AccessDenied".to_string(), 4);
    metric
}

/// A map of one field: its name and the bytes of its value.
fn one_field(name: &str, value: &[u8]) -> Vec<u8> {
    let mut bytes = msgp::append_string(msgp::append_map_header(Vec::new(), 1), name);
    bytes.extend_from_slice(value);
    bytes
}

#[test]
fn a_metric_goes_on_the_wire_as_a_map_of_nine_named_fields() {
    let bytes = metric().marshal_msg(Vec::new()).unwrap();
    assert_eq!(
        field_names(&bytes),
        ["DeploymentID", "Endpoint", "TotalDowntime", "LastOnline", "Online", "Latency", "ReplicatedSize", "ReplicatedCount", "Failed"]
    );
}

#[test]
fn the_names_downtime_and_times_of_a_metric_come_back_from_the_wire() {
    let original = metric();
    let mut back = SRMetric::default();
    assert!(back.unmarshal_msg(&original.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!((back.deployment_id.as_str(), back.endpoint.as_str()), ("dep-2", "http://site2.example.com:9000"));
    assert_eq!(back.total_downtime, Duration::from_millis(1500));
    assert_eq!(back.last_online, original.last_online);
    assert!(back.online);
}

#[test]
fn the_latency_sizes_and_failures_of_a_metric_come_back_from_the_wire_and_are_written_the_same() {
    let original = metric();
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let mut back = SRMetric::default();
    back.unmarshal_msg(&bytes).unwrap();
    assert_eq!(back.latency, original.latency);
    assert_eq!((back.replicated_size, back.replicated_count), (4096, 3));
    assert_eq!(back.failed, original.failed);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), bytes);
}

#[test]
fn a_metric_that_is_cut_short_or_holds_a_value_of_the_wrong_type_is_refused() {
    let bytes = metric().marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(SRMetric::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
    let text = msgp::append_string(Vec::new(), "x");
    let number = msgp::append_int64(Vec::new(), 1);
    for (name, wrong_value) in [
        ("DeploymentID", &number),
        ("Endpoint", &number),
        ("Online", &text),
        ("TotalDowntime", &text),
        ("LastOnline", &text),
        ("ReplicatedSize", &text),
        ("ReplicatedCount", &text),
        ("Latency", &number),
        ("Failed", &number),
    ] {
        let error = SRMetric::default().unmarshal_msg(&one_field(name, wrong_value)).unwrap_err();
        assert!(error.to_string().ends_with(&format!(" at {name}")), "{name}: {error}");
    }
}

#[test]
fn a_status_survives_the_trip_with_its_rates_latency_and_failures() {
    let stats = busy_stats();
    let statuses = stats.status_by_deployment.read();
    let original = &statuses["dep-2"];
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    assert_eq!(field_names(&bytes), ["ReplicatedSize", "Failed", "ReplicatedCount", "Latency", "lt", "st", "Endpoint", "Secure"]);

    let mut back = SRStatus::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((back.replicated_size, back.replicated_count), ((1 << 20) + 512, 2));
    assert_eq!((back.endpoint.as_str(), back.secure), ("site2.example.com:9000", true));
    assert!(back.xfer_rate_lrg.is_some() && back.xfer_rate_sml.is_some());
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), bytes, "what was read is written the same");

    let failed = &statuses["dep-3"];
    let mut back_failed = SRStatus::default();
    back_failed.unmarshal_msg(&failed.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!(back_failed.failed.to_metric(), failed.failed.to_metric());
    assert_eq!(back_failed.failed.to_metric().totals.bytes, 7);
}

#[test]
fn a_status_without_rates_writes_nil_for_them_and_clears_the_rates_it_is_read_into() {
    let bytes = SRStatus::default().marshal_msg(Vec::new()).unwrap();
    let nil_rates = [0xa2, b'l', b't', 0xc0, 0xa2, b's', b't', 0xc0];
    assert!(bytes.windows(nil_rates.len()).any(|window| window == nil_rates), "the large and the small rate are nil");

    let mut back = SRStatus { xfer_rate_lrg: Some(new_xfer_stats()), xfer_rate_sml: Some(new_xfer_stats()), replicated_count: 9, ..Default::default() };
    back.unmarshal_msg(&bytes).unwrap();
    assert!(back.xfer_rate_lrg.is_none() && back.xfer_rate_sml.is_none());
    assert_eq!(back.replicated_count, 0);
}

#[test]
fn a_status_skips_the_fields_it_does_not_know() {
    let mut bytes = msgp::append_map_header(Vec::new(), 3);
    bytes = msgp::append_string(bytes, "FromTheFuture");
    bytes = msgp::append_array_header(bytes, 2);
    bytes = msgp::append_int64(bytes, 1);
    bytes = msgp::append_int64(bytes, 2);
    bytes = msgp::append_string(bytes, "Secure");
    bytes = msgp::append_bool(bytes, true);
    bytes = msgp::append_string(bytes, "Endpoint");
    bytes = msgp::append_string(bytes, "site4:9000");
    let mut back = SRStatus::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((back.secure, back.endpoint.as_str()), (true, "site4:9000"));
}

#[test]
fn a_status_that_is_cut_short_or_mistyped_is_refused() {
    let full = busy_stats().status_by_deployment.read()["dep-2"].marshal_msg(Vec::new()).unwrap();
    for length in 0..full.len() {
        assert!(SRStatus::default().unmarshal_msg(&full[..length]).is_err(), "{length} of {} bytes", full.len());
    }

    let text = msgp::append_string(Vec::new(), "x");
    let number = msgp::append_int64(Vec::new(), 1);
    for (name, field, wrong_value) in [
        ("ReplicatedSize", "ReplicatedSize", &text),
        ("ReplicatedCount", "ReplicatedCount", &text),
        ("Endpoint", "Endpoint", &number),
        ("Secure", "Secure", &text),
        ("Failed", "Failed", &number),
        ("Latency", "Latency", &number),
        ("lt", "XferRateLrg", &number),
        ("st", "XferRateSml", &number),
    ] {
        let error = SRStatus::default().unmarshal_msg(&one_field(name, wrong_value)).unwrap_err();
        assert!(error.to_string().ends_with(&format!(" at {field}")), "{name}: {error}");
    }
    assert!(SRStatus::default().unmarshal_msg(&number).is_err(), "not a map");
}

#[test]
fn the_statistics_of_a_site_survive_the_trip_and_replace_what_the_reader_held() {
    let original = busy_stats();
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    assert_eq!(field_names(&bytes), ["ReplicaSize", "ReplicaCount", "M"]);

    let back = new_stats();
    back.status_by_deployment.write().insert("stale".to_string(), SRStatus::default());
    let mut reader = back.clone();
    assert!(reader.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((back.replica_size.load(Ordering::SeqCst), back.replica_count.load(Ordering::SeqCst)), (100, 2));
    let statuses = back.status_by_deployment.read();
    assert_eq!(statuses.keys().cloned().collect::<std::collections::BTreeSet<_>>(), ["dep-2", "dep-3"].map(String::from).into_iter().collect());
    let originals = original.status_by_deployment.read();
    for deployment in ["dep-2", "dep-3"] {
        assert_eq!(statuses[deployment].marshal_msg(Vec::new()).unwrap(), originals[deployment].marshal_msg(Vec::new()).unwrap(), "{deployment}");
    }
}

#[test]
fn the_statistics_keep_what_the_message_does_not_carry_and_drop_the_targets_that_are_nil() {
    let stats = busy_stats();
    let mut message = msgp::append_map_header(Vec::new(), 1);
    message = msgp::append_string(message, "ReplicaSize");
    message = msgp::append_int64(message, 5);
    let mut reader = stats.clone();
    assert!(reader.unmarshal_msg(&message).unwrap().is_empty());
    assert_eq!((stats.replica_size.load(Ordering::SeqCst), stats.replica_count.load(Ordering::SeqCst)), (5, 2), "the count is not in the message");
    assert_eq!(stats.status_by_deployment.read().len(), 2, "the targets are not in the message");

    // {"FromTheFuture": 1, "ReplicaCount": 8, "M": {"dep-2": nil, "dep-9": {}}}
    let mut message = msgp::append_map_header(Vec::new(), 3);
    message = msgp::append_string(message, "FromTheFuture");
    message = msgp::append_int64(message, 1);
    message = msgp::append_string(message, "ReplicaCount");
    message = msgp::append_int64(message, 8);
    message = msgp::append_string(message, "M");
    message = msgp::append_map_header(message, 2);
    message = msgp::append_string(message, "dep-2");
    message = msgp::append_nil(message);
    message = msgp::append_string(message, "dep-9");
    message = SRStatus::default().marshal_msg(message).unwrap();
    message.extend_from_slice(b"tail");
    assert_eq!(reader.unmarshal_msg(&message).unwrap(), b"tail");
    assert_eq!(stats.replica_count.load(Ordering::SeqCst), 8);
    let statuses = stats.status_by_deployment.read();
    assert_eq!(statuses.keys().cloned().collect::<Vec<_>>(), ["dep-9"], "a nil target is dropped, the others replace the old ones");
}

#[test]
fn statistics_that_are_cut_short_or_mistyped_are_refused_and_leave_the_reader_as_it_was() {
    let bytes = busy_stats().marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        let stats = busy_stats();
        let mut reader = stats.clone();
        assert!(reader.unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
        assert_eq!(stats.replica_size.load(Ordering::SeqCst), 100, "{length}: nothing is stored from a message that fails");
        assert_eq!(stats.status_by_deployment.read().len(), 2);
    }
    let text = msgp::append_string(Vec::new(), "x");
    for name in ["ReplicaSize", "ReplicaCount", "M"] {
        let error = new_stats().unmarshal_msg(&one_field(name, &text)).unwrap_err();
        assert!(error.to_string().ends_with(&format!(" at {name}")), "{name}: {error}");
    }
    let mut reader = new_stats();
    assert!(reader.unmarshal_msg(&[0x01]).is_err(), "not a map");
    let mut bad_target = msgp::append_map_header(Vec::new(), 1);
    bad_target = msgp::append_string(bad_target, "dep-2");
    bad_target = msgp::append_int64(bad_target, 1);
    let error = reader.unmarshal_msg(&one_field("M", &bad_target)).unwrap_err();
    assert!(error.to_string().ends_with(" at M"), "{error}");
}
